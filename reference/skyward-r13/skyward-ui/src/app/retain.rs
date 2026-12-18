//! The choice to keep SK after a completed ZIP and its asynchronous result.
use super::*;

pub const RETAIN_WAIT: Text = ["正在写入并校验 SK，请勿断电或重启", "正在寫入並校驗 SK，請勿斷電或重啟", "Writing and verifying SK. Do not power off or restart"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RetainSk {
    #[default]
    Idle,
    Pending,
    Running,
    Done(String),
    Failed(String),
}

impl App {
    /// Capture can fail before the ZIP runs. Keep that reason on its success page.
    /// Without a cached copy retention cannot run, so the default check is cleared
    /// and leaving does not start a write that is guaranteed to fail.
    pub fn retain_capture_failed(&mut self, message: String) {
        self.state.retain_selected = false;
        self.state.retain_sk = RetainSk::Failed(message);
        self.refresh();
    }

    pub fn retain_sk_pending(&self) -> bool {
        self.state.retain_supported && self.state.retain_selected
            && matches!(self.state.install, Install::Finished { outcome: Outcome::Ran { .. }, .. })
            && matches!(self.state.retain_sk, RetainSk::Pending | RetainSk::Running | RetainSk::Failed(_))
    }

    /// Navigation waits for the checked reinstall. The original action runs once.
    pub(super) fn retain_gate(&mut self, action: Action, now: u64) -> Option<Vec<Effect>> {
        if self.state.retain_sk == RetainSk::Running {
            self.say(self.state.lang.pick(RETAIN_WAIT), now);
            return Some(Vec::new());
        }
        let leaving = matches!(action, Action::Back | Action::CloseSearch | Action::Skip
            | Action::Open(_) | Action::RebootTo(_) | Action::Dismiss | Action::EnterRecovery
            | Action::Sideload | Action::InstallEntry | Action::ChooseEntry(_) | Action::LibraryOpen(_));
        if leaving && self.retain_sk_pending() {
            self.state.retain_next = Some(action);
            self.state.retain_sk = RetainSk::Running;
            self.wake(now);
            self.refresh();
            return Some(vec![Effect::RetainSk]);
        }
        None
    }

    /// Only a completed and verified reinstall can resume the deferred exit.
    pub fn retain_finished(&mut self, result: Result<String, String>, now: u64) -> Vec<Effect> {
        if self.state.retain_sk != RetainSk::Running { return Vec::new(); }
        let next = self.state.retain_next.take();
        self.state.retain_sk = match result {
            Ok(message) => RetainSk::Done(message),
            Err(message) => RetainSk::Failed(message),
        };
        self.wake(now);
        self.refresh();
        if matches!(self.state.retain_sk, RetainSk::Done(_)) {
            if let Some(action) = next { return self.act(action, now); }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn finished() -> App {
        let mut app = App::new(Screen::Home, 1080, 2400, 2.75);
        app.state.retain_supported = true;
        app.begin_install(Install::Scripting { stage: None, running: true }, Source::File(Place::Storage), Some("clean-v6.zip".into()));
        app.open(Screen::Installing);
        app.install(Event::Finished(Outcome::Ran { wipe_cache: false }), 0);
        app
    }

    #[test]
    fn zip_success_offers_default_checked_retention_and_preview() {
        let mut app = finished();
        assert!(app.state.retain_selected);
        assert_eq!(app.state.retain_sk, RetainSk::Pending);
        let (f, i) = (fonts(), info());
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Toggle(Switch::RetainSk)));
        if let Some(dir) = std::env::var_os("HAYDN_DIRECT_PREVIEWS") {
            let mut canvas = Canvas::new(1080, 2400);
            app.compose(&mut canvas, &f, &i, "12:00", 1000);
            app.tick(2000);
            app.compose(&mut canvas, &f, &i, "12:00", 2000);
            canvas.write_png(std::fs::File::create(std::path::Path::new(&dir).join("zip-retain-sk.png")).unwrap()).unwrap();
        }
    }

    #[test]
    fn checked_exit_runs_once_and_reboots_only_after_verified_success() {
        let mut app = finished();
        assert_eq!(app.act(Action::RebootTo(Target::System), 1), vec![Effect::RetainSk]);
        assert_eq!(app.state.retain_sk, RetainSk::Running);
        assert!(app.act(Action::Back, 2).is_empty());
        assert!(app.act(Action::Sideload, 2).is_empty());
        assert!(app.act(Action::Toggle(Switch::RetainSk), 2).is_empty());
        assert!(app.confirmed(Confirm::Reboot, 2).is_empty());
        assert_eq!(app.screen(), Screen::Installing);
        assert_eq!(app.retain_finished(Ok("A/B 校验通过".into()), 3), vec![Effect::Reboot(Target::System)]);
        assert!(app.retain_finished(Ok("duplicate".into()), 4).is_empty());
    }

    #[test]
    fn confirmed_system_reboot_also_waits_when_pending_on_another_page() {
        let mut app = finished();
        app.open(Screen::Reboot);
        app.state.reboot = 0;
        assert_eq!(app.confirmed(Confirm::Reboot, 1), vec![Effect::RetainSk]);
        assert_eq!(app.retain_finished(Ok("校验通过".into()), 2), vec![Effect::Reboot(Target::System)]);
    }

    #[test]
    fn unchecked_exit_does_not_write_and_next_install_defaults_on() {
        let mut app = finished();
        assert!(app.act(Action::Toggle(Switch::RetainSk), 1).is_empty());
        assert!(!app.state.retain_selected);
        assert_eq!(app.act(Action::RebootTo(Target::System), 2), vec![Effect::Reboot(Target::System)]);
        app.begin_install(Install::Starting, Source::Computer, None);
        assert!(app.state.retain_selected);
        assert_eq!(app.state.retain_sk, RetainSk::Idle);
    }

    #[test]
    fn leaving_by_back_home_and_new_install_cannot_skip_checked_retention() {
        for action in [Action::Back, Action::Open(Screen::Home), Action::Sideload] {
            let mut app = finished();
            assert_eq!(app.act(action, 1), vec![Effect::RetainSk]);
            assert_eq!(app.screen(), Screen::Installing);
        }
        let mut app = finished();
        assert_eq!(app.back(1), vec![Effect::RetainSk]);
    }

    #[test]
    fn capture_failure_unchecks_retention_and_allows_leaving_or_manual_retry() {
        let mut app = finished();
        app.retain_capture_failed("没有可用的 SK 缓存".into());
        assert!(matches!(app.state.retain_sk, RetainSk::Failed(_)));
        assert!(!app.state.retain_selected);
        assert!(!app.retain_sk_pending());
        assert!(app.act(Action::Back, 1).is_empty());
        assert_eq!(app.screen(), Screen::Home);
        let mut app = finished();
        app.retain_capture_failed("没有可用的 SK 缓存".into());
        app.act(Action::Toggle(Switch::RetainSk), 2);
        assert!(app.state.retain_selected);
        let mut app = finished();
        app.retain_capture_failed("没有可用的 SK 缓存".into());
        app.act(Action::Toggle(Switch::RetainSk), 2);
        assert_eq!(app.act(Action::Back, 3), vec![Effect::RetainSk]);
        assert_eq!(app.screen(), Screen::Installing);
    }

    #[test]
    fn runtime_failure_keeps_checked_retry_until_user_opts_out() {
        let mut app = finished();
        assert_eq!(app.act(Action::Back, 1), vec![Effect::RetainSk]);
        assert!(app.retain_finished(Err("SK 写入未完成".into()), 2).is_empty());
        assert_eq!(app.screen(), Screen::Installing);
        assert!(app.state.retain_selected);
        assert!(matches!(app.state.retain_sk, RetainSk::Failed(_)));
        assert_eq!(app.act(Action::Back, 3), vec![Effect::RetainSk]);
        assert!(app.retain_finished(Err("SK 写入未完成".into()), 4).is_empty());
        app.act(Action::Toggle(Switch::RetainSk), 5);
        assert!(app.act(Action::Back, 6).is_empty());
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn only_successful_zip_has_retention_not_ota_images_or_failed_installs() {
        for outcome in [Outcome::Cancelled, Outcome::Refused(Refusal::Unknown), Outcome::Installed { slot: Slot::A, wipe: false }, Outcome::Ran { wipe_cache: false }, Outcome::Flashed { partition: "boot", slots: vec![Slot::A] }] {
            let mut app = finished();
            app.state.retain_sk = RetainSk::Idle;
            app.install(Event::Finished(outcome.clone()), 1);
            assert_eq!(app.retain_sk_pending(), matches!(outcome, Outcome::Ran { .. }));
        }
        let mut app = finished();
        app.state.retain_supported = false;
        assert!(!app.retain_sk_pending());
        assert_eq!(app.act(Action::RebootTo(Target::System), 1), vec![Effect::Reboot(Target::System)]);
    }
}
