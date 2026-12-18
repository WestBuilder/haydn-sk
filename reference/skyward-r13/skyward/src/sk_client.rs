//! A single SKD5 session. The same worker that starts the helper stays
//! alive until shutdown because the helper uses PR_SET_PDEATHSIG.
use crate::sk_protocol::{self, Reply, Session};
use anyhow::Result;
use skyward_sys::worker::{self, Teller, Told, Worker};
use skyward_ui::app::LockInput;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Client {
    // Drop order matters: close the only sender, waking poll with HUP,
    // before Worker::drop joins the thread. No timeout on human input.
    requests: Teller<LockInput>,
    worker: Worker<io::Result<Reply>>,
    session: Session,
}

impl Client {
    pub fn start() -> Result<Self> {
        let (requests, input) = worker::telling()?;
        let worker = Worker::start("sk-decrypt", move |events| {
            if let Err(error) = run(input, &events) {
                events.tell(Err(error));
            }
        })?;
        Ok(Self {
            requests,
            worker,
            session: Session::default(),
        })
    }

    pub fn submit(&mut self, code: LockInput) -> Result<()> {
        self.session.submit(code.bytes())?;
        if !self.requests.tell(code) {
            self.session = Session::Closed;
            return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
        }
        Ok(())
    }

    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    pub fn take(&mut self) -> Option<io::Result<Reply>> {
        // Only one request can be pending. If the helper also died
        // while idle, its final error supersedes the stale prompt.
        self.worker
            .events()
            .pop()
            .map(|event| self.session.received(event))
    }
}

fn run(input: Told<LockInput>, events: &Teller<io::Result<Reply>>) -> io::Result<()> {
    let mut child = Command::new("/system/bin/skyward")
        .arg("sk-helper")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = converse(&mut child, input, events);
    // EOF lets an idle helper exit. If it is stuck in the platform
    // service, terminate it and reap it without waiting on the screen.
    drop(child.stdin.take());
    drop(child.stdout.take());
    for _ in 0..5 {
        if let Ok(Some(_)) = child.try_wait() {
            return result;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let _ = child.kill();
    let _ = std::thread::Builder::new()
        .name("sk-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });
    result
}

fn converse(
    child: &mut Child,
    input: Told<LockInput>,
    events: &Teller<io::Result<Reply>>,
) -> io::Result<()> {
    let out = child.stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
    let incoming = child.stdout.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
    let mut probing = true;
    sk_protocol::send(out, None)?;
    loop {
        let deadline = Instant::now() + TIMEOUT;
        if !wait(input.fd(), incoming.as_raw_fd(), Some(deadline))? {
            return Ok(());
        }
        // The helper writes one atomic five-byte frame per request.
        // Reject partial or concatenated frames, including trailing logs.
        let mut frame = [0; 6];
        let n = incoming.read(&mut frame)?;
        let reply = sk_protocol::parse(&frame[..n], probing)?;
        if !events.tell(Ok(reply)) || matches!(reply, Reply::Open | Reply::Plain | Reply::Layout) {
            return Ok(());
        }
        probing = false;
        if !wait(input.fd(), incoming.as_raw_fd(), None)? {
            return Ok(());
        }
        let mut batch = input.take();
        if batch.len() != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let code = batch.remove(0);
        // At most 258 bytes into an empty pipe, with no other writer.
        // Drop the zeroizing buffer before waiting for a result.
        sk_protocol::send(out, Some(code.bytes()))?;
        drop(code);
    }
}

/// A deadline means we expect a backend response. Otherwise only an
/// explicit UI submission is valid. Closing the UI always cancels both.
fn wait(ui: RawFd, backend: RawFd, deadline: Option<Instant>) -> io::Result<bool> {
    let mut fds = [ui, backend].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        let timeout = match deadline {
            None => -1,
            Some(t) => {
                let left = t.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                left.as_millis().max(1) as libc::c_int
            }
        };
        let count = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
        if count < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if count == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if fds[0].revents & libc::POLLHUP != 0 {
            return Ok(false);
        }
        let expected = usize::from(deadline.is_some());
        if fds[expected].revents & libc::POLLIN == 0 || fds[1 - expected].revents != 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        return Ok(true);
    }
}
