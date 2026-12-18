//! Skyward owns the first frame. Storage discovery can complete on the
//! worker while the splash is being drawn. No session or credential is
//! needed for the animation.
use super::*;

const FADE_AT: u64 = 480;
const END: u64 = 700;

#[derive(Default)]
pub(super) struct Intro {
    art: Option<(u64, GlowClock, Sprite)>,
    fade: Option<Canvas>,
}

impl App {
    /// A rejected request never gets an installer event. Only undo the matching
    /// page transition. The caller checks that no installer or transfer is live.
    pub fn direct_install_denied(&mut self, fx: &Effect, storage_lost: bool) {
        if !self.state.direct { return; }
        // Back pops Installing before the runtime handles Cancel. In that
        // case clear only the abandoned state and leave the current page up.
        if self.screen() != Screen::Installing {
            if matches!(fx, Effect::Cancel) && self.state.install == Install::Ending
                && matches!(self.state.source, Source::Computer | Source::File(_) | Source::Opened { .. }) {
                self.begin_install(Install::Idle, Source::Computer, None);
                self.refresh();
            }
            return;
        }
        match (&self.state.install, self.state.source, fx) {
            (Install::Starting, Source::Computer, Effect::Sideload) => (),
            (Install::Checking { stage: None, .. }, Source::File(p), Effect::InstallFile(q, _)) if p == *q => (),
            (Install::Checking { stage: None, .. }, Source::Opened { .. }, Effect::InstallPath(_)) => (),
            (Install::Ending, Source::Computer | Source::File(_) | Source::Opened { .. }, Effect::Cancel) => (),
            _ => return,
        }
        self.begin_install(Install::Idle, Source::Computer, None);
        if storage_lost && self.state.data.storage_open() {
            self.state.data = Data::Closed;
            self.state.backup[2] = false;
        }
        self.end_turn();
        self.shown = None;
        self.enter_recovery();
    }

    /// A denied listing cannot finish the navigation requested by Back.
    /// Leave only the active browser. Late callbacks must not dismiss other pages.
    pub fn direct_listing_denied(&mut self, fx: &Effect) {
        if !self.state.direct { return; }
        match (self.screen(), fx) {
            (Screen::Files, Effect::ReadDir(_)) => (),
            (Screen::Choose(page), Effect::ReadPlace(place, _)) if page == *place => (),
            _ => return,
        }
        self.end_turn();
        self.shown = None;
        self.state.clip = None;
        self.state.clash = None;
        self.state.file = None;
        self.state.asking_delete = false;
        self.state.new_name.clear();
        self.state.files = Folder::new("/sdcard");
        self.state.storage = Folder::new("");
        self.state.drive = Folder::new("");
        if self.state.data.storage_open() {
            self.state.data = Data::Closed;
            self.state.backup[2] = false;
        }
        self.enter_recovery();
    }

    /// Call once on the fresh decrypt page, after settings, before arrive().
    /// The home page underneath makes Back equivalent to choosing Not now.
    pub fn start_direct(&mut self) {
        if self.state.direct || self.stack.len() != 1 || self.screen() != Screen::Decrypt {
            return;
        }
        self.state.direct = true;
        self.state.twrp_return = false;
        self.state.reboot = 0;
        self.state.file_transfer = false;
        self.stack.insert(0, (Screen::Home, 0.0, Focus::Unset));
        self.intro = Some(Intro::default());
        self.refresh();
    }

    /// Keep a cached Skyward wordmark over the same animated field as About.
    /// The last 220 ms reveal the actual page, with no extra startup delay
    /// when the storage result is slow or an error needs user attention.
    pub(super) fn compose_intro(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, clock: &str, now: u64) -> bool {
        let Some(mut intro) = self.intro.take() else { return false };
        let t = self.theme();
        let (start, glow, mark) = intro.art.get_or_insert_with(|| {
            let mark = widgets::wordmark(&t, f, "Skyward", self.h as f32 * 0.47 - t.m.dp(16.0), t.m.dp(42.0));
            (now, GlowClock::new(t.hero.glow, 0), mark)
        });
        let elapsed = now.saturating_sub(*start);
        if elapsed >= END { return false; }
        let ease = |v: f32| { let k = v.clamp(0.0, 1.0); k * k * (3.0 - 2.0 * k) };
        let rise = ease(elapsed as f32 / 410.0);
        let fade = ease(elapsed.saturating_sub(FADE_AT) as f32 / (END - FADE_AT) as f32);
        glow.advance(elapsed);
        let field = glow::sample(glow, self.w as usize, self.h as usize, FIELD_CELL, 0.88, t.pal.bg, 1.0);
        let dither = self.dither.get_or_insert_with(|| glow::Dither::new(self.w as usize, self.h as usize));
        glow::paint_band(out, &field, 0, dither);
        glow::ink_wordmark(out, &field, &glow.look().ink, mark, 0.90 + 0.10 * rise, 1.0 - fade, 1.0, dither);
        if fade > 0.0 {
            let page = intro.fade.get_or_insert_with(|| Canvas::new(self.w, self.h));
            self.compose_page(page, f, info, clock, now);
            out.lay(page, 0, 0, fade);
        }
        self.intro = Some(intro);
        true
    }

    /// Discard partial input and in-flight gestures on exit, sleep or a
    /// change of lock. Do not cache the old page for the slide animation.
    pub(super) fn clear_lock_input(&mut self) {
        self.state.code.clear();
        self.state.pattern.zeroize();
        if self.screen() == Screen::Decrypt {
            self.state.layer = Layer::Letters;
            self.state.held = None;
            self.top_mut().2 = Focus::Unset;
            self.drag = Drag::Idle;
            self.button = None;
            self.chord = None;
            self.toast = None;
            self.end_turn();
            self.refresh();
        }
    }

    pub(super) fn update_lock_page(&mut self) {
        self.clear_lock_input();
        if self.state.direct && self.screen() == Screen::Decrypt
            && matches!(self.state.data, Data::Open | Data::OwnerStorage | Data::PlainStorage)
            && self.stack.len() == 2 && self.stack[0].0 == Screen::Home
        {
            self.stack.pop();
            self.settle_page();
        }
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn direct_plain_storage_is_readable_and_keeps_whole_data_backup_disabled() {
        let (fonts, info) = (fonts(), haydn());
        let mut app = direct();
        app.intro = None;
        app.state.backup[2] = true;
        app.plain_storage();
        assert_eq!(app.state.data, Data::PlainStorage);
        assert!(app.state.data.storage_open());
        assert!(!app.state.backup[2]);
        assert_eq!(crate::fmt::data(Lang::Hans, &app.state.data), "只读可用");
        app.compose(&mut Canvas::new(1080, 2400), &fonts, &info, "12:00", 1);
        let _ = app.act(Action::Skip, 2);
        assert_eq!(app.screen(), Screen::Home);
        assert_eq!(app.act(Action::Open(Screen::Files), 3), vec![Effect::ReadDir("/sdcard".into())]);
        assert_eq!(app.screen(), Screen::Files);
        app.set_files("/sdcard".into(), Ok(Vec::new()), 0);
        assert_eq!(app.key(Key::Back, 4), vec![Effect::ReadDir("/".into())]);
        app.key_up(Key::Back, 4);
        app.set_files("/".into(), Ok(Vec::new()), 0);
        assert!(app.key(Key::Back, 5).is_empty());
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.act(Action::BackupPart(2), 6).is_empty());
        assert!(!app.state.backup[2]);
    }


    fn haydn() -> DeviceInfo {
        DeviceInfo { model: "Redmi K40 Pro".into(), codename: "haydn".into(), panel: Some((1080, 2400)),
            slot: Some(Slot::A), os_version: Some(REQUIRED_OS.into()), ..info() }
    }

    fn direct() -> App {
        let mut app = App::new(Screen::Decrypt, 1080, 2400, 2.75);
        app.state.twrp_return = true;
        app.start_direct();
        app.start_direct();
        assert!(!app.state.twrp_return && !app.state.file_transfer);
        assert_eq!(app.arrive(), vec![Effect::OpenData]);
        assert!(app.arrive().is_empty());
        app
    }

    fn save(name: &str, screen: &Canvas) {
        if let Some(dir) = std::env::var_os("HAYDN_DIRECT_PREVIEWS") {
            screen.write_png(std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap()).unwrap();
        }
    }

    #[test]
    fn direct_denied_parent_read_leaves_files_and_drops_the_selection() {
        let mut a = direct();
        a.intro = None;
        a.inherited_storage(false);
        a.push(Screen::Files);
        a.state.files = Folder::new("/sdcard/Download/photos");
        a.state.clip = Some(Clip { op: FileOp::Copy, path: "/sdcard/stale".into() });
        a.state.asking_delete = true;
        let fx = a.back(1);
        assert_eq!(fx, vec![Effect::ReadDir("/sdcard/Download".into())]);
        a.direct_listing_denied(&fx[0]);
        assert_eq!((a.screen(), a.stack.len()), (Screen::Home, 1));
        assert_eq!(a.state.files, Folder::new("/sdcard"));
        assert!(a.state.clip.is_none() && !a.state.asking_delete);
        assert!(!a.state.data.storage_open());
        assert!(a.act(Action::Open(Screen::Files), 2).is_empty());
        assert_eq!(a.screen(), Screen::Home);
        assert_eq!(a.act(Action::Open(Screen::Reboot), 3), vec![Effect::ReadSlots]);
        assert_eq!(a.confirmed(Confirm::Reboot, 4), vec![Effect::Reboot(Target::System)]);
    }

    #[test]
    fn direct_denied_parent_read_leaves_the_picker_only_for_its_own_place() {
        for place in [Place::Storage, Place::UsbDrive] {
            let mut a = direct();
            a.intro = None;
            a.data_waiting(None);
            a.push(Screen::Choose(place));
            a.state.storage = Folder::new("Download/sub");
            a.state.drive = Folder::new("Download/sub");
            let fx = a.back(1);
            assert_eq!(fx, vec![Effect::ReadPlace(place, "Download".into())]);
            a.direct_listing_denied(&Effect::ReadDir("/".into()));
            assert_eq!(a.screen(), Screen::Choose(place));
            a.direct_listing_denied(&fx[0]);
            assert_eq!(a.screen(), Screen::Home);
            assert_eq!(a.state.storage, Folder::new(""));
            assert_eq!(a.state.drive, Folder::new(""));
            assert!(!a.state.data.storage_open());
        }
    }

    #[test]
    fn direct_stale_listing_does_not_interrupt_a_different_page() {
        let mut a = direct();
        a.intro = None;
        a.data_waiting(Some((0, Keys::Digits)));
        a.direct_listing_denied(&Effect::ReadDir("/".into()));
        assert_eq!(a.screen(), Screen::Decrypt);
        assert!(matches!(a.state.data, Data::Locked { .. }));
        a.data_waiting(None);
        a.push(Screen::Reboot);
        a.direct_listing_denied(&Effect::ReadPlace(Place::Storage, String::new()));
        assert_eq!(a.screen(), Screen::Reboot);
        assert!(a.state.data.storage_open());
    }

    #[test]
    fn direct_first_frame_uses_sk_and_reveals_the_lock_without_accepting_blind_input() {
        let (f, i) = (fonts(), haydn());
        for dark in [false, true] {
            let mut a = direct();
            a.state.dark = dark;
            let mut screen = Canvas::new(1080, 2400);
            a.compose(&mut screen, &f, &i, "12:00", 25_000);
            assert_eq!(a.deadline(25_000), Some(0));
            let initial = screen.data.clone();
            a.data_waiting(Some((0, Keys::Digits)));
            assert!(a.key(Key::Back, 25_110).is_empty());
            let (x, y) = spot(&mut a, &f, &i, Action::Skip);
            assert!(a.touch(Touch::Down(x,y), &f, 25_120).is_empty());
            for elapsed in [400, 580, END] {
                a.tick(25_000 + elapsed);
                assert!(a.take_dirty());
                a.compose(&mut screen, &f, &i, "12:00", 25_000 + elapsed);
                assert!(screen.data != initial);
                if elapsed == 400 { save(if dark { "splash-dark.png" } else { "splash.png" }, &screen); }
            }
            assert!(a.intro.is_none());
            a.touch(Touch::Up, &f, 25_800);
            assert_eq!(a.screen(), Screen::Decrypt);
            if !dark { save("pin.png", &screen); }
            for (keys, name) in [(Keys::Pattern, "pattern.png"), (Keys::Letters, "password.png")] {
                a.data_waiting(Some((0, keys)));
                a.compose(&mut screen, &f, &i, "12:00", 26_000);
                assert_eq!(a.frame(&f, &i).pattern.is_some(), keys == Keys::Pattern);
                assert_eq!(a.frame(&f, &i).hits.iter().any(|h| matches!(h.action, Action::Type(_))), keys == Keys::Letters);
                if !dark { save(name, &screen); }
            }
        }
    }

    #[test]
    fn direct_success_leads_home_and_reboot_has_no_handoff_control() {
        let (f, i) = (fonts(), haydn());
        for lang in Lang::ALL {
            let mut a = direct();
            a.take_settings(None, Some(lang));
            a.data_waiting(None);
            assert_eq!((a.screen(), a.stack.len(), &a.state.data), (Screen::Home, 1, &Data::Open));
            let mut screen = Canvas::new(1080, 2400);
            a.compose(&mut screen, &f, &i, "12:00", 0);
            a.compose(&mut screen, &f, &i, "12:00", END);
            if lang == Lang::Hans { save("home.png", &screen); }
            for dest in [Screen::Decrypt, Screen::Reboot] {
                let rect = a.frame(&f,&i).hits.iter().find(|h| h.action == Action::Open(dest)).unwrap().rect;
                assert!(rect.y + rect.h <= 2400.0);
            }
            assert_eq!(tap_at(&mut a, &f, &i, Action::Open(Screen::Reboot), 800), vec![Effect::ReadSlots]);
            a.tick(900);
            a.compose(&mut screen, &f, &i, "12:00", 900);
            a.tick(2600);
            a.compose(&mut screen, &f, &i, "12:00", 2600);
            if lang == Lang::Hans { save("reboot.png", &screen); }
            assert!(a.frame(&f,&i).hits.iter().all(|h| h.action != Action::RebootTarget(TARGETS.len())));
            assert_eq!(a.confirmed(Confirm::Reboot, 3000), vec![Effect::Reboot(Target::System)]);
            a.state.twrp_return = true;
            a.state.reboot = TARGETS.len();
            assert!(!pages::confirm_label(Confirm::Reboot, &a.state).0.contains("TWRP"));
            assert!(a.confirmed(Confirm::Reboot, 3001).is_empty());
        }
    }

    #[test]
    fn direct_skip_back_and_sleep_drop_partial_input_and_reopen_on_the_same_user() {
        let (f, i) = (fonts(), haydn());
        let mut a = direct();
        a.intro = None;
        a.data_waiting(Some((0, Keys::Digits)));
        tap(&mut a,&f,&i,Action::Type(Cap::Char('2')));
        assert!(!a.state.code.is_empty());
        tap(&mut a,&f,&i,Action::Skip);
        assert_eq!(a.screen(), Screen::Home);
        assert!(a.state.code.is_empty() && !a.state.data.storage_open());
        assert!(tap(&mut a,&f,&i,Action::Open(Screen::Decrypt)).is_empty());
        a.data_waiting(Some((0, Keys::Pattern)));
        a.join(&a.theme(), 0);
        assert!(!a.state.pattern.is_empty());
        assert!(a.key(Key::Back, 200).is_empty());
        assert_eq!(a.screen(), Screen::Home);
        assert!(a.state.pattern.is_empty());
        tap_at(&mut a,&f,&i,Action::Open(Screen::Decrypt), 300);
        assert!(a.frame(&f,&i).pattern.is_some());
        assert!(a.key(Key::Power, 400).is_empty());
        assert!(a.key(Key::VolumeDown, 410).is_empty());
        a.data_waiting(Some((0, Keys::Letters)));
        tap_at(&mut a,&f,&i,Action::Type(Cap::Char('a')), 500);
        assert!(!a.state.code.is_empty());
        a.sleep(600);
        assert!(a.state.code.is_empty() && a.state.held.is_none());
    }

    #[test]
    fn unsupported_storage_offers_android_without_rebooting_on_tap() {
        let (f, i) = (fonts(), haydn());
        for lang in Lang::ALL {
            let mut a = direct();
            a.intro = None;
            a.state.lang = lang;
            a.state.reboot = 1;
            a.storage_layout_unsupported();
            assert_ne!(a.state.data.access_notice(), DECRYPT_FIRST);
            assert_eq!(Data::Closed.access_notice(), DECRYPT_FIRST);
            let mut screen = Canvas::new(1080, 2400);
            a.compose(&mut screen, &f, &i, "12:00", 1);
            if lang == Lang::Hans { save("storage-r8.png", &screen); }
            assert_eq!(tap_at(&mut a, &f, &i, Action::Open(Screen::Reboot), 10), vec![Effect::ReadSlots]);
            assert_eq!(a.screen(), Screen::Reboot);
            assert_eq!(a.state.reboot, 0);
            assert_eq!(a.state.confirm, 0.0);
            assert!(a.key(Key::Back, 250).is_empty());
            assert_eq!(a.screen(), Screen::Decrypt);
            assert_eq!(a.state.data, Data::UnsupportedLayout);
            assert_eq!(tap_at(&mut a, &f, &i, Action::Open(Screen::Reboot), 500), vec![Effect::ReadSlots]);
            assert_eq!(a.confirmed(Confirm::Reboot, 700), vec![Effect::Reboot(Target::System)]);
            assert!(!a.state.data.storage_open());
        }
    }

    #[test]
    fn direct_unsupported_layout_keeps_files_closed_without_retry() {
        let (f, i) = (fonts(), haydn());
        for lang in Lang::ALL {
            let mut a = direct();
            a.intro = None;
            a.state.lang = lang;
            a.storage_layout_unsupported();
            assert_eq!(a.screen(), Screen::Decrypt);
            assert!(!a.state.data.storage_open());
            assert_eq!(a.state.data, Data::UnsupportedLayout);
            let frame = a.frame(&f, &i);
            assert!(frame.pattern.is_none());
            assert_eq!(frame.hits.len(), 2);
            assert!(frame.hits.iter().all(|h| matches!(h.action, Action::Skip | Action::Open(Screen::Reboot))));
            assert!(a.act(Action::OpenData, 1).is_empty());
            tap(&mut a, &f, &i, Action::Skip);
            assert_eq!(a.screen(), Screen::Home);
            assert!(tap(&mut a, &f, &i, Action::Open(Screen::Decrypt)).is_empty());
            assert_eq!(a.screen(), Screen::Decrypt);
            assert!(a.key(Key::Back, 200).is_empty());
            assert_eq!(a.screen(), Screen::Home);
            assert_eq!(a.state.data, Data::UnsupportedLayout);
        }
    }

    #[test]
    fn direct_failure_retries_and_closed_secondary_profiles_remain_locked() {
        let (f, i) = (fonts(), haydn());
        let mut a = direct();
        a.intro = None;
        a.data_failed("Storage unavailable".into());
        assert_eq!(a.screen(), Screen::Decrypt);
        assert_eq!(tap(&mut a,&f,&i,Action::OpenData), vec![Effect::OpenData]);
        a.data_waiting(Some((0, Keys::Digits)));
        a.unlock_failed("Try again".into(), 200);
        assert!(!a.state.data.storage_open());
        a.data_waiting(Some((10, Keys::Pattern)));
        assert!(a.frame(&f,&i).pattern.is_some());
        assert_eq!(a.screen(), Screen::Decrypt);
        a.inherited_storage(false);
        assert_eq!((a.screen(), &a.state.data), (Screen::Home, &Data::OwnerStorage));
        assert!(!a.state.backup[2]);
    }

    #[test]
    fn direct_back_when_locked_keeps_access_to_home_and_deferred_results_do_not_navigate() {
        let (f, i) = (fonts(), haydn());
        let mut a = direct();
        a.intro = None;
        assert!(a.key(Key::Back, 0).is_empty());
        assert_eq!((a.screen(), a.stack.len()), (Screen::Home, 1));
        tap(&mut a, &f, &i, Action::Open(Screen::Reboot));
        a.data_waiting(None);
        assert_eq!(a.screen(), Screen::Reboot);
    }

    #[test]
    fn direct_limits_typed_bytes_and_redacts_the_credential() {
        let mut a = direct();
        a.intro = None;
        a.data_waiting(Some((0, Keys::Letters)));
        for _ in 0..254 { a.act(Action::Type(Cap::Char('a')), 0); }
        a.act(Action::Type(Cap::Char('你')), 1);
        assert_eq!(a.state.code.bytes().len(), 254);
        a.act(Action::Type(Cap::Char('é')), 2);
        a.act(Action::Type(Cap::Space), 3);
        assert_eq!(a.state.code.bytes().len(), 256);
        a.act(Action::Type(Cap::Backspace), 4);
        assert_eq!(a.state.code.bytes().len(), 254);
        let fx = a.act(Action::Type(Cap::Enter), 5);
        assert!(matches!(&fx[..], [Effect::Unlock { code, .. }] if code.bytes().len() == 254));
        let shown = format!("{fx:?}");
        assert!(shown.contains("redacted") && !shown.contains("aaaa"));
        assert!(a.state.code.is_empty());
        assert!(a.act(Action::Type(Cap::Enter), 6).is_empty());
    }

    #[test]
    fn direct_unavailable_storage_blocks_install_but_keeps_inspection_and_exit() {
        for data in [Data::Closed, Data::Opening, Data::Failed("test".into()), Data::Erased,
                     Data::Locked { user: 0, keys: Keys::Digits, checking: false }, Data::UnsupportedLayout] {
            let mut a = direct();
            a.intro = None;
            a.state.data = Data::Closed;
            a.act(Action::Skip, 0);
            a.state.data = data.clone();
            for page in [Screen::Install, Screen::Installing, Screen::Files,
                         Screen::Choose(Place::Storage), Screen::Choose(Place::UsbDrive)] {
                assert!(a.act(Action::Open(page), 1).is_empty());
                assert!(a.arrive_at(page).is_empty());
                assert_eq!(a.screen(), Screen::Home);
            }
            assert!(a.act(Action::Sideload, 1).is_empty());
            assert!(a.act(Action::ChooseEntry(0), 1).is_empty());
            assert!(a.act(Action::OpenAncestor(0), 1).is_empty());
            assert!(a.install_file(Place::UsbDrive, "test.zip".into(), 10, 1).is_empty());
            assert!(a.install_opened("/sdcard/test.zip".into(), 10, 1).is_empty());
            assert_eq!(a.state.install, Install::Idle);
            assert_eq!(a.state.data, data);
            assert_eq!(a.act(Action::Open(Screen::Hybrid), 2), vec![Effect::Hybrid(HybridOp::Inspect, None)]);
            a.hybrid_finished(Err("test".into()));
            a.back(3);
            assert_eq!(a.act(Action::Open(Screen::Reboot), 4), vec![Effect::ReadSlots]);
            assert_eq!(a.confirmed(Confirm::Reboot, 5), vec![Effect::Reboot(Target::System)]);
        }
    }

    #[test]
    fn direct_denied_install_clears_only_the_matching_pending_page() {
        let mut a = direct();
        a.intro = None;
        a.inherited_storage(false);
        assert_eq!(a.act(Action::Sideload, 1), vec![Effect::Sideload]);
        a.direct_install_denied(&Effect::InstallPath("/sdcard/test.zip".into()), true);
        assert_eq!(a.state.install, Install::Starting);
        a.direct_install_denied(&Effect::Sideload, false);
        assert_eq!((a.screen(), a.stack.len()), (Screen::Home, 1));
        assert!(a.state.data.storage_open());
        assert_eq!(a.state.install, Install::Idle);
        assert_eq!(a.act(Action::Sideload, 2), vec![Effect::Sideload]);
        assert_eq!(a.back(3), vec![Effect::Cancel]);
        assert_eq!(a.state.install, Install::Ending);
        a.direct_install_denied(&Effect::Cancel, true);
        assert_eq!((a.screen(), &a.state.install), (Screen::Home, &Install::Idle));
        let fx = a.install_file(Place::UsbDrive, "test.zip".into(), 10, 2);
        a.direct_install_denied(&Effect::InstallFile(Place::Storage, "test.zip".into()), true);
        assert_eq!(a.screen(), Screen::Installing);
        a.direct_install_denied(&fx[0], true);
        assert_eq!(a.screen(), Screen::Home);
        assert_eq!(a.state.install, Install::Idle);
        assert!(!a.state.data.storage_open() && a.state.package_name.is_none());
        a.push(Screen::Reboot);
        a.direct_install_denied(&fx[0], true);
        assert_eq!(a.screen(), Screen::Reboot);
        let mut normal = App::new(Screen::Home, 1080, 2400, 2.75);
        assert_eq!(normal.act(Action::Sideload, 3), vec![Effect::Sideload]);
        normal.direct_install_denied(&Effect::Sideload, true);
        assert_eq!(normal.state.install, Install::Starting);
    }

    #[test]
    fn direct_skipping_does_not_grant_files_or_a_shell() {
        let mut a = direct();
        a.intro = None;
        a.data_waiting(Some((0, Keys::Digits)));
        a.act(Action::Skip, 0);
        for page in [Screen::Files, Screen::Modules, Screen::DataApps, Screen::Terminal] {
            assert!(a.act(Action::Open(page), 1).is_empty());
            assert_eq!(a.screen(), Screen::Home);
            assert!(a.arrive_at(page).is_empty());
        }
        assert!(a.act(Action::TerminalHere, 1).is_empty());
        a.data_waiting(None);
        assert!(matches!(a.act(Action::Open(Screen::Files), 2).as_slice(), [Effect::ReadDir(_)]));
    }

    #[test]
    fn direct_last_lock_frame_is_never_saved_or_slid() {
        let (f, i) = (fonts(), haydn());
        let mut a = direct();
        a.intro = None;
        let mut out = Canvas::new(1080, 2400);
        a.data_waiting(Some((0, Keys::Pattern)));
        a.join(&a.theme(), 0);
        a.compose(&mut out, &f, &i, "12:00", 0);
        assert!(a.shown.is_none());
        a.act(Action::Skip, 1);
        assert!(a.turn.is_none() && a.frame.is_none() && a.state.pattern.is_empty());
        a.key(Key::Power, 2);
        assert!(a.key(Key::VolumeDown, 3).is_empty());
        a.compose(&mut out, &f, &i, "12:00", 4);
        assert!(!a.lock_frame);
    }

    #[test]
    fn model_manager_returns_home_and_never_dispatches_partition_writes() {
        let (f, i) = (fonts(), haydn());
        for slot in [Slot::A, Slot::B] {
            let mut a = direct();
            a.intro = None;
            a.data_waiting(None);
            assert_eq!(tap(&mut a, &f, &i, Action::Open(Screen::Hybrid)), vec![Effect::Hybrid(HybridOp::Inspect, None)]);
            let mut r = HybridReport { slot, version: None, image: ImageState::Haydn,
                backup_access: BackupAccess::Writable, sha: "a".repeat(64), package: LocalFile::Valid,
                backup: LocalFile::Valid, blocked: None };
            for image in [ImageState::Haydn, ImageState::SharedOs4, ImageState::Test5, ImageState::Other] {
                r.image = image;
                for version in [None, Some(REQUIRED_OS.into()), Some("changed".into())] {
                    r.version = version;
                    a.hybrid_finished(Ok(r.clone()));
                    for op in [HybridOp::Install, HybridOp::Restore] {
                        assert!(a.frame(&f, &i).hits.iter().all(|h| h.action != Action::ChooseHybrid(op)));
                        assert!(a.act(Action::ChooseHybrid(op), 10).is_empty());
                        assert!(a.state.hybrid.picked.is_none());
                        a.state.hybrid.picked = Some(op);
                        assert!(a.confirmed(Confirm::Hybrid(op), 20).is_empty());
                        a.state.hybrid.picked = None;
                    }
                }
            }
            tap_back(&mut a, &f, &i, 100);
            assert_eq!(a.screen(), Screen::Home);
        }
    }

    #[test]
    fn model_backup_requires_open_storage_and_a_fresh_swipe() {
        let (f, i) = (fonts(), haydn());
        let mut a = direct();
        a.intro = None;
        a.data_waiting(None);
        assert_eq!(tap(&mut a, &f, &i, Action::Open(Screen::Hybrid)), vec![Effect::Hybrid(HybridOp::Inspect, None)]);
        let r = HybridReport { slot: Slot::A, version: None, image: ImageState::StockOs1,
            backup_access: BackupAccess::Writable, sha: "a".repeat(64), package: LocalFile::Unavailable,
            backup: LocalFile::Missing, blocked: Some("仅允许原版备份".into()) };
        let op = HybridOp::Backup;
        a.hybrid_finished(Ok(r.clone()));
        assert!(a.confirmed(Confirm::Hybrid(op), 1).is_empty());
        tap(&mut a, &f, &i, Action::ChooseHybrid(op));
        a.state.data = Data::Closed;
        assert!(a.confirmed(Confirm::Hybrid(op), 2).is_empty());
        a.state.data = Data::Open;
        a.hybrid_finished(Ok(r.clone()));
        tap(&mut a, &f, &i, Action::ChooseHybrid(op));
        assert_eq!(swipe(&mut a, &f, &i, Confirm::Hybrid(op)), vec![Effect::Hybrid(op, Some(r))]);
        assert!(a.confirmed(Confirm::Hybrid(op), 3).is_empty());
        a.hybrid_finished(Err("readback failed".into()));
        tap_back(&mut a, &f, &i, 100);
        assert_eq!(a.screen(), Screen::Home);
    }

    #[test]
    fn direct_manager_cannot_request_writes_even_with_a_verified_older_image() {
        let (f, i) = (fonts(), haydn());
        let mut a = direct();
        a.intro = None;
        a.data_waiting(None);
        assert_eq!(tap(&mut a,&f,&i,Action::Open(Screen::Hybrid)), vec![Effect::Hybrid(HybridOp::Inspect, None)]);
        let mut r = HybridReport { slot: Slot::A, version: Some(REQUIRED_OS.into()), image: ImageState::Test4,
            backup_access: BackupAccess::Writable,
            sha: "0123456789ab".into(), package: LocalFile::Valid, backup: LocalFile::Valid, blocked: None };
        a.hybrid_finished(Ok(r.clone()));
        for op in [HybridOp::Install, HybridOp::Restore] {
            assert!(r.allows(op));
            assert!(a.frame(&f,&i).hits.iter().all(|h| h.action != Action::ChooseHybrid(op)));
            a.act(Action::ChooseHybrid(op), 10);
            assert!(a.state.hybrid.picked.is_none());
            a.state.hybrid.picked = Some(op);
            assert!(a.confirmed(Confirm::Hybrid(op), 50).is_empty());
            a.state.hybrid.picked = None;
        }
        r.image = ImageState::Stock;
        r.backup = LocalFile::Missing;
        for access in [BackupAccess::ReadOnly, BackupAccess::Unknown] {
            r.backup_access = access;
            a.hybrid_finished(Ok(r.clone()));
            let frame = a.frame(&f, &i);
            assert!(frame.hits.iter().any(|h| h.action == Action::ChooseHybrid(HybridOp::Inspect)));
            assert!(frame.hits.iter().all(|h| h.action != Action::ChooseHybrid(HybridOp::Backup)));
            a.act(Action::ChooseHybrid(HybridOp::Backup), 60);
            assert!(a.state.hybrid.picked.is_none());
            a.state.hybrid.picked = Some(HybridOp::Backup);
            assert!(a.confirmed(Confirm::Hybrid(HybridOp::Backup), 70).is_empty());
        }
        r.backup_access = BackupAccess::Writable;
        a.hybrid_finished(Ok(r));
        assert!(a.frame(&f,&i).hits.iter().any(|h| h.action == Action::ChooseHybrid(HybridOp::Backup)));
    }
}
