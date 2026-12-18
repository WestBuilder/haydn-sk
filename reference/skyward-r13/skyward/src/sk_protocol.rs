//! Strict, one-owner SKD5 conversation. The probe carries no user input.
use std::io::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Pin,
    Password,
    Pattern,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Locked(Mode),
    Plain,
    Layout,
    Open,
    Retry,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn valid_body(v: &[u8]) -> bool {
    (1..=256).contains(&v.len()) && !v.contains(&0) && v != b"!"
}

impl Mode {
    /// Mirror sk_session.hpp before passing anything to the backend.
    fn accepts(self, v: &[u8]) -> bool {
        if !valid_body(v) {
            return false;
        }
        match self {
            Self::Password => true,
            Self::Pin => v.len() >= 4 && v.iter().all(u8::is_ascii_digit),
            Self::Pattern => {
                (4..=9).contains(&v.len())
                    && v.iter()
                        .enumerate()
                        .all(|(i, ch)| (b'1'..=b'9').contains(ch) && !v[..i].contains(ch))
            }
        }
    }
}

/// Only taking a lock type or a retry response enables one submission.
/// No input is stored here, even while a reply is pending.
#[derive(Default)]
pub enum Session {
    #[default]
    Probing,
    Ready(Mode),
    Checking(Mode),
    Closed,
}

impl Session {
    pub fn submit(&mut self, bytes: &[u8]) -> io::Result<()> {
        let Self::Ready(mode) = *self else {
            return Err(io::ErrorKind::WouldBlock.into());
        };
        if !mode.accepts(bytes) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        *self = Self::Checking(mode);
        Ok(())
    }

    pub fn received(&mut self, reply: io::Result<Reply>) -> io::Result<Reply> {
        let previous = std::mem::replace(self, Self::Closed);
        let reply = reply?;
        *self = match (previous, reply) {
            (Self::Probing, Reply::Locked(mode)) | (Self::Checking(mode), Reply::Retry) => {
                Self::Ready(mode)
            }
            (Self::Probing, Reply::Plain) => Self::Closed,
            (Self::Probing, Reply::Layout) => Self::Closed,
            (Self::Probing | Self::Checking(_), Reply::Open) => Self::Closed,
            _ => return Err(invalid()),
        };
        Ok(reply)
    }
}

pub fn send(out: &mut impl Write, code: Option<&[u8]>) -> io::Result<()> {
    let body = match code {
        None => &[][..],
        Some(v) if valid_body(v) => v,
        _ => return Err(invalid()),
    };
    out.write_all(&(body.len() as u16).to_be_bytes())?;
    out.write_all(body)?;
    out.flush()
}

pub fn parse(frame: &[u8], probing: bool) -> io::Result<Reply> {
    match frame {
        b"SKD5P" if probing => Ok(Reply::Locked(Mode::Pin)),
        b"SKD5N" if probing => Ok(Reply::Locked(Mode::Password)),
        b"SKD5G" if probing => Ok(Reply::Locked(Mode::Pattern)),
        b"SKD5U" if probing => Ok(Reply::Plain),
        b"SKD5L" if probing => Ok(Reply::Layout),
        b"SKD5O" => Ok(Reply::Open),
        b"SKD5R" if !probing => Ok(Reply::Retry),
        _ => Err(invalid()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_storage_reply_is_probe_only_and_terminal() {
        assert_eq!(parse(b"SKD5U", true).unwrap(), Reply::Plain);
        assert!(parse(b"SKD5U", false).is_err());
        assert!(parse(b"SKD5UO", true).is_err());
        let mut session = Session::default();
        assert_eq!(session.received(parse(b"SKD5U", true)).unwrap(), Reply::Plain);
        assert!(matches!(session, Session::Closed));
        assert!(session.submit(b"1234").is_err());
        for mut session in [Session::Ready(Mode::Pin), Session::Checking(Mode::Pin), Session::Closed] {
            assert!(session.received(Ok(Reply::Plain)).is_err());
        }
    }

    #[test]
    fn layout_reply_is_probe_only_and_terminal() {
        assert_eq!(parse(b"SKD5L", true).unwrap(), Reply::Layout);
        assert!(parse(b"SKD5L", false).is_err());
        assert!(parse(b"SKD5LO", true).is_err());
        let mut session = Session::default();
        assert_eq!(session.received(parse(b"SKD5L", true)).unwrap(), Reply::Layout);
        assert!(matches!(session, Session::Closed));
        assert!(session.received(Ok(Reply::Open)).is_err());
        for mut s in [Session::Ready(Mode::Pin), Session::Checking(Mode::Pin), Session::Closed] {
            assert!(s.received(Ok(Reply::Layout)).is_err());
            assert!(matches!(s, Session::Closed));
        }
    }
    #[test]
    fn first_request_has_no_payload() {
        let mut out = Vec::new();
        send(&mut out, None).unwrap();
        assert_eq!(out, [0, 0]);
    }
    #[test]
    fn length_is_bytes_in_network_order() {
        let mut out = Vec::new();
        send(&mut out, Some(&[b'x'; 256])).unwrap();
        assert_eq!(&out[..2], &[1, 0]);
        assert_eq!(out.len(), 258);
        out.clear();
        send(&mut out, Some("汉字".as_bytes())).unwrap();
        assert_eq!(&out[..2], &[0, 6]);
        assert_eq!(out.len(), 8);
    }
    #[test]
    fn malformed_input_never_writes_a_header() {
        for v in [b"".as_slice(), b"!", b"x\0y", &[b'x'; 257]] {
            let mut out = Vec::new();
            assert!(send(&mut out, Some(v)).is_err());
            assert!(out.is_empty());
        }
    }
    #[test]
    fn lock_types_only_on_probe() {
        for (v, m) in [
            (b"SKD5P", Mode::Pin),
            (b"SKD5G", Mode::Pattern),
            (b"SKD5N", Mode::Password),
        ] {
            assert_eq!(parse(v, true).unwrap(), Reply::Locked(m));
            assert!(parse(v, false).is_err());
        }
        assert_eq!(parse(b"SKD5R", false).unwrap(), Reply::Retry);
        assert!(parse(b"SKD5R", true).is_err());
    }
    #[test]
    fn no_guessing_on_error_or_bad_framing() {
        for probing in [true, false] {
            assert_eq!(parse(b"SKD5O", probing).unwrap(), Reply::Open);
            for v in [
                b"".as_slice(),
                b"SKD5E",
                b"SKD5",
                b"SKD5O!",
                b"SKD4O",
                b"SKD5?",
                b"log O",
            ] {
                assert!(parse(v, probing).is_err());
            }
        }
    }
    #[test]
    fn mode_checks_match_teamwin_session() {
        assert!(Mode::Pin.accepts(&[b'0'; 4]));
        assert!(Mode::Pin.accepts(&[b'0'; 256]));
        assert!(Mode::Password.accepts("样例!".as_bytes()));
        assert!(Mode::Pattern.accepts(b"1357"));
        assert!(Mode::Pattern.accepts(b"123456789"));
        for mode in [Mode::Pin, Mode::Pattern, Mode::Password] {
            for bytes in [b"".as_slice(), b"!", b"a\0b", &[b'1'; 257]] {
                assert!(!mode.accepts(bytes));
            }
        }
        for bytes in [b"123".as_slice(), b"123a"] {
            assert!(!Mode::Pin.accepts(bytes));
            assert!(!Mode::Pattern.accepts(bytes));
        }
        for bytes in [b"1351".as_slice(), b"1230", b"1234567891"] {
            assert!(!Mode::Pattern.accepts(bytes));
        }
    }
    #[test]
    fn only_one_explicit_submission_per_response() {
        let mut session = Session::default();
        let data = [b'0'; 6];
        assert!(session.submit(&data).is_err());
        session.received(parse(b"SKD5P", true)).unwrap();
        assert!(session.submit(b"text").is_err());
        session.submit(&data).unwrap();
        assert!(session.submit(&data).is_err());
        session.received(parse(b"SKD5R", false)).unwrap();
        assert!(session.submit(b"text").is_err());
        session.submit(&[b'1'; 5]).unwrap();
        session.received(parse(b"SKD5O", false)).unwrap();
        assert!(session.submit(&data).is_err());
    }
    #[test]
    fn errors_and_unsolicited_success_are_terminal() {
        let mut session = Session::default();
        session.received(parse(b"SKD5G", true)).unwrap();
        assert!(session.received(Ok(Reply::Open)).is_err());
        assert!(session.submit(b"1357").is_err());
        for error in [
            io::ErrorKind::TimedOut,
            io::ErrorKind::BrokenPipe,
            io::ErrorKind::InvalidData,
        ] {
            let mut session = Session::default();
            session.received(parse(b"SKD5N", true)).unwrap();
            session.submit(b"sample").unwrap();
            assert_eq!(
                session.received(Err(error.into())).unwrap_err().kind(),
                error
            );
            assert!(session.submit(b"sample").is_err());
            assert!(session.received(Ok(Reply::Retry)).is_err());
        }
    }
    #[test]
    fn already_open_does_not_accept_input() {
        let mut session = Session::default();
        assert_eq!(
            session.received(parse(b"SKD5O", true)).unwrap(),
            Reply::Open
        );
        assert!(session.submit(b"sample").is_err());
    }
}
