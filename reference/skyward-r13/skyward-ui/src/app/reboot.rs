//! The reboot page and the fastboot page: where the phone leaves for, and
//! how fastboot stands.

use super::*;

/// Where the reboot page sends the device, in the order it lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    System,
    Recovery,
    Fastboot,
    Bootloader,
    Edl,
    PowerOff,
}

pub const TARGETS: [Target; 6] = [Target::System, Target::Recovery, Target::Fastboot, Target::Bootloader, Target::Edl, Target::PowerOff];

/// Where the fastboot page goes, in the order it lists them: the volume
/// keys move between them and the power key takes one.
pub const FASTBOOT_CHOICES: [(Text, Action); 4] = [
    (["重启到系统", "重新啟動到系統", "Reboot to system"], Action::RebootTo(Target::System)),
    (["进入恢复模式", "進入復原模式", "Enter recovery"], Action::EnterRecovery),
    (["重启到 Bootloader", "重新啟動到 Bootloader", "Reboot to bootloader"], Action::RebootTo(Target::Bootloader)),
    (["关机", "關機", "Power off"], Action::RebootTo(Target::PowerOff)),
];

/// How far a computer has the USB port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbLink {
    /// No cable, or nothing answering at its other end.
    Unplugged,
    /// Plugged in, with the computer still setting the port up.
    Connecting,
    /// Set up by the computer, which can send commands.
    Connected,
}

/// Fastboot as its page shows it: whether the phone's fastbootd runs and
/// how far a computer has the port, as the runtime last read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fastboot {
    pub running: bool,
    pub link: UsbLink,
}

impl App {
    /// The runtime read whether fastbootd runs and how far a computer has
    /// the port: keep it and show it if it changed.
    pub fn set_fastboot(&mut self, running: bool, link: UsbLink) {
        let now = Fastboot { running, link };
        if self.state.fastboot != now {
            self.state.fastboot = now;
            self.refresh();
        }
    }

    /// Fastboot has stopped and the recovery is up: its pages start again
    /// from the home page, which nothing can go back from to fastboot.
    pub fn enter_recovery(&mut self) {
        self.stack = vec![(Screen::Home, 0.0, Focus::Unset)];
        self.settle_page();
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn haydn_home_to_system_reboot_with_no_slot_response() {
        let f = fonts();
        let i = DeviceInfo { slot: Some(Slot::A), codename: "haydn".into(), model: "Redmi K40 Pro".into(),
            panel: Some((1080, 2400)), snapshot: SnapshotState::Unknown, os_version: Some("OS4.0.31.0.XEOCNXM".into()), ..info() };
        for dark in [false, true] {
            for lang in [Lang::Hans, Lang::Hant, Lang::En] {
                let mut app = App::new(Screen::Home, 1080, 2400, 2.75);
                app.take_settings(None, Some(lang));
                app.state.dark = dark;
                app.state.file_transfer = false;
                app.state.twrp_return = true;
                app.state.vibrate = false;
                app.state.has_haptics = false;
                assert!(!app.state.dual_boot && !app.state.recovery_partitions);
                app.inherited_storage(false);
                app.set_efs_available(false);
                app.set_update(Standing::Unknown);
                assert!(app.arrive().is_empty());
                let mut screen = Canvas::new(1080, 2400);
                app.compose(&mut screen, &f, &i, "12:00", 0);
                let capture = |name: &str, screen: &Canvas| {
                    if let Some(dir) = std::env::var_os("HAYDN_UI_PREVIEWS")
                        && lang == Lang::Hans && !dark {
                        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
                        screen.write_png(file).unwrap();
                    }
                };
                capture("home.png", &screen);
                assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Open(Screen::Search)));
                for page in [Screen::Files, Screen::DataApps, Screen::Modules, Screen::Hybrid, Screen::Settings] {
                    assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Open(page)));
                }
                assert!(screen.data.chunks_exact(4).any(|p| p[..3].iter().all(|v| *v > 96)));
                assert!(screen.data.chunks_exact(4).any(|p| p[..3].iter().all(|v| *v < 96)));
                let open = Action::Open(Screen::Reboot);
                let home = app.frame(&f, &i);
                let mut rows = home.hits.iter().filter(|h| h.action == open);
                let row = rows.next().unwrap().rect;
                assert!(rows.next().is_none());
                assert!(row.y > 0.0 && row.y + row.h <= 2400.0, "reboot row offscreen at {}", row.y);
                assert!(home.hits.iter().any(|h| h.action == Action::Open(Screen::Update) && h.rect.y < row.y));
                assert_eq!(tap(&mut app, &f, &i, open), vec![Effect::ReadSlots]);
                assert_eq!(app.screen(), Screen::Reboot);
                app.compose(&mut screen, &f, &i, "12:00", 1);
                app.tick(1500);
                app.compose(&mut screen, &f, &i, "12:00", 1500);
                let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
                assert!(track.y + track.h <= 2400.0 && track.x + track.w <= 1080.0);
                let y = track.centre().1;
                assert!(app.touch(Touch::Down(track.x + track.h / 2.0, y), &f, 1700).is_empty());
                assert!(app.touch(Touch::Move(track.x + track.w / 2.0, y), &f, 1800).is_empty());
                assert!(app.touch(Touch::Up, &f, 1900).is_empty());
                app.set_boot_slots(Err("Boot HAL timeout".into()));
                app.tick(2500);
                app.compose(&mut screen, &f, &i, "12:00", 2500);
                capture("reboot.png", &screen);
                let mut partial = App::new(Screen::Slot, 1080, 2400, 2.75);
                partial.take_settings(None, Some(lang));
                partial.state.dark = dark;
                partial.set_slot_report(Ok(skyward_vab::SlotReport { next: None, source: "HIDL 1.1", bootable: [Some(true), None], successful: [Some(true), None] }));
                partial.compose(&mut screen, &f, &i, "12:00", 2500);
                capture("slot.png", &screen);
                assert!(partial.frame(&f, &i).hits.iter().all(|h| !matches!(h.action, Action::PickSlot(_) | Action::Confirm(Confirm::Slot))));
                assert_eq!(app.state.reboot, 0);
                assert!(app.touch(Touch::Down(track.x + track.h / 2.0, y), &f, 2600).is_empty());
                assert!(app.touch(Touch::Move(track.x + track.w / 2.0, y), &f, 2750).is_empty());
                assert!(app.touch(Touch::Move(track.x + track.w, y), &f, 2900).is_empty());
                assert_eq!(app.touch(Touch::Up, &f, 3000), vec![Effect::Reboot(Target::System)]);
            }
        }
    }

    #[test]
    fn haydn_reboot_stays_visible_with_low_battery_update_and_slot_alerts() {
        let f = fonts();
        let i = DeviceInfo { slot: Some(Slot::A), codename: "haydn".into(), model: "Redmi K40 Pro".into(),
            panel: Some((1080, 2400)), snapshot: SnapshotState::Unknown, os_version: Some("OS4.0.31.0.XEOCNXM".into()),
            battery: Some(battery_at(3, skyward_info::Charge::Discharging)), ..info() };
        for lang in [Lang::Hans, Lang::Hant, Lang::En] {
            let mut app = App::new(Screen::Home, 1080, 2400, 2.75);
            app.take_settings(None, Some(lang));
            app.inherited_storage(false);
            app.set_efs_available(false);
            app.set_boot_slots(Ok(BootSlots { active: Slot::B, bootable: [true; 2], successful: [true, false] }));
            let home = app.frame(&f, &i);
            let row = |screen| home.hits.iter().find(|h| h.action == Action::Open(screen)).unwrap().rect;
            let reboot = row(Screen::Reboot);
            assert!(row(Screen::Update).y < reboot.y && row(Screen::Slot).y < reboot.y);
            assert!(reboot.y + reboot.h <= 2400.0 && reboot.y < row(Screen::Install).y);
            assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Reboot)), vec![Effect::ReadSlots]);
            assert_eq!(app.state.reboot, 0);
        }
    }

    #[test]
    fn returning_to_twrp_is_explicit_and_never_requests_a_reboot() {
        let f = fonts();
        let i = DeviceInfo { slot: Some(Slot::A), codename: "haydn".into(), ..info() };
        let select = Action::RebootTarget(TARGETS.len());
        for lang in [Lang::Hans, Lang::Hant, Lang::En] {
            let mut app = App::new(Screen::Home, 1080, 2400, 2.75);
            app.take_settings(None, Some(lang));
            app.open(Screen::Reboot);
            assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == select));
            app.state.twrp_return = true;
            app.refresh();
            assert!(tap(&mut app, &f, &i, select).is_empty());
            assert!(pages::confirm_label(Confirm::Reboot, &app.state).0.contains("TWRP"));
            assert_eq!(swipe(&mut app, &f, &i, Confirm::Reboot), vec![Effect::ReturnToTwrp]);
            app.back(5);
            app.open(Screen::Reboot);
            assert_eq!(swipe(&mut app, &f, &i, Confirm::Reboot), vec![Effect::Reboot(Target::System)]);
        }
    }

    #[test]
    fn reopening_defaults_to_system_when_boot_control_is_unavailable() {
        let (f, i) = (fonts(), DeviceInfo { slot: Some(Slot::A), ..info() });
        let mut app = App::new(Screen::Home, 1080, 2400, 2.75);
        app.open(Screen::Reboot);
        app.act(Action::RebootTarget(1), 0);
        app.open(Screen::Slot);
        app.back(10);
        assert_eq!(app.state.reboot, 1);
        app.back(20);
        app.open(Screen::Reboot);
        assert_eq!(app.state.reboot, 0);
        app.set_boot_slots(Err("Boot HAL timeout".into()));
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        assert!(track.y + track.h <= 2400.0);
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Reboot), vec![Effect::Reboot(Target::System)]);
    }

    #[test]
    fn swiping_the_knob_reboots_to_the_chosen_target() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::RebootTarget(3));
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        let y = track.centre().1;
        app.touch(Touch::Down(track.x + track.h / 2.0, y), &f, 0);
        app.touch(Touch::Move(track.x + track.w / 2.0, y), &f, 0);
        app.touch(Touch::Move(track.x + track.w, y), &f, 0);
        let fx = app.touch(Touch::Up, &f, 0);
        assert_eq!(fx, vec![Effect::Reboot(Target::Bootloader)]);
        assert_eq!(app.state.confirm, 0.0, "the knob springs back");
    }

    #[test]
    fn letting_go_halfway_does_not_reboot() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        let y = track.centre().1;
        app.touch(Touch::Down(track.x + track.h / 2.0, y), &f, 0);
        app.touch(Touch::Move(track.x + track.w / 2.0, y), &f, 0);
        assert!(app.touch(Touch::Up, &f, 0).is_empty());
    }

    #[test]
    fn fastboot_is_chosen_and_restarted_to_like_any_target() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let fastboot = TARGETS.iter().position(|t| *t == Target::Fastboot).unwrap();
        tap(&mut app, &f, &i, Action::RebootTarget(fastboot));
        assert_eq!(app.state.reboot, fastboot);
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Reboot), vec![Effect::Reboot(Target::Fastboot)]);
    }

    #[test]
    fn the_fastboot_page_is_worked_with_the_keys() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        let choice = |k: usize| Some(Stop::Hit(FASTBOOT_CHOICES[k].1));
        assert_eq!(lit(&mut app, &f, &i), choice(0), "the first choice is lit as the page opens");
        assert!(press(&mut app, Key::VolumeDown, 0).is_empty());
        assert_eq!(lit(&mut app, &f, &i), choice(1), "down moves to the next choice");
        assert!(app.key(Key::Power, 0).is_empty(), "power takes it as it comes up");
        assert_eq!(app.key_up(Key::Power, 0), vec![Effect::EnterRecovery]);
        assert!(app.display_on(), "power leaves the panel on here");
        press(&mut app, Key::VolumeUp, 0);
        press(&mut app, Key::VolumeUp, 0);
        assert_eq!(lit(&mut app, &f, &i), choice(FASTBOOT_CHOICES.len() - 1), "up from the first goes round to the last");
        assert_eq!(press(&mut app, Key::Power, 0), vec![Effect::Reboot(Target::PowerOff)]);
        assert_eq!(tap(&mut app, &f, &i, Action::RebootTo(Target::Bootloader)), vec![Effect::Reboot(Target::Bootloader)], "a touch takes a choice too");
        assert!(press(&mut app, Key::Back, 0).is_empty());
        assert_eq!(app.screen(), Screen::Fastboot, "there is nothing to go back to");
    }

    #[test]
    fn the_recovery_comes_up_from_fastboot_at_the_home_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        app.frame(&f, &i);
        app.enter_recovery();
        assert_eq!(app.screen(), Screen::Home);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "fastboot is not behind it");
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::Open(Screen::Search))), "the keys go on working the pages");
        app.touch(Touch::Down(W as f32 / 2.0, 200.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert_eq!(press(&mut app, Key::Power, 0), vec![Effect::Ticks]);
        assert!(!app.display_on(), "with the light put out, power turns the panel off");
    }
}
