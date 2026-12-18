//! Confirmation and operation availability. Device I/O lives in the runtime.
use super::*;

pub const REQUIRED_OS: &str = "OS4.0.31.0.XEOCNXM";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HybridOp { Inspect, Backup, Install, Restore }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Source boot classification. StockV7 stays separate so a shared ramdisk
/// never silently claims the v6 kernel or installed system version.
pub enum ImageState { Stock, SharedOs4, StockV7, StockOs1, Skkk, Test4, Test5, Test5V7, Haydn, Other }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalFile { Missing, Valid, Invalid, Unavailable }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupAccess { Writable, ReadOnly, Unknown }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HybridReport {
    pub slot: Slot,
    pub version: Option<String>,
    pub image: ImageState,
    pub sha: String,
    pub backup: LocalFile,
    pub backup_access: BackupAccess,
    pub package: LocalFile,
    pub blocked: Option<String>,
}
impl HybridReport {
    pub fn allows_in(&self, op: HybridOp, direct: bool, storage_open: bool) -> bool {
        if !direct { return self.allows(op); }
        match op {
            HybridOp::Inspect => true,
            HybridOp::Backup => storage_open && self.allows(op),
            HybridOp::Install | HybridOp::Restore => false,
        }
    }

    pub fn allows(&self, op: HybridOp) -> bool {
        use HybridOp::*;
        match op {
            Inspect => true,
            Backup => matches!(self.image, ImageState::Stock | ImageState::SharedOs4
                | ImageState::StockV7 | ImageState::StockOs1 | ImageState::Skkk | ImageState::Other)
                && self.backup == LocalFile::Missing && self.backup_access == BackupAccess::Writable,
            Install | Restore => self.version.as_deref() == Some(REQUIRED_OS) && self.blocked.is_none()
                && self.backup == LocalFile::Valid && matches!(self.image, ImageState::Stock | ImageState::Test4)
                && if op == Install { self.package == LocalFile::Valid } else { self.image == ImageState::Test4 },
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HybridPage {
    pub report: Option<HybridReport>,
    pub picked: Option<HybridOp>,
    pub running: Option<HybridOp>,
    pub message: Option<String>,
}
impl App {
    pub(super) fn run_hybrid(&mut self, op: HybridOp) -> Vec<Effect> {
        let (direct, open) = (self.state.direct, self.state.data.storage_open());
        let h = &mut self.state.hybrid;
        if self.stack.last().map(|v| v.0) != Some(Screen::Hybrid) || h.running.is_some() { return vec![]; }
        if op != HybridOp::Inspect && (!h.report.as_ref().is_some_and(|r| r.allows_in(op, direct, open)) || h.picked != Some(op)) { return vec![]; }
        let previous = h.report.take().filter(|_| op != HybridOp::Inspect);
        h.running = Some(op);
        h.picked = None;
        h.message = None;
        self.top_mut().1 = 0.0;
        self.state.confirm = 0.0;
        self.refresh();
        vec![Effect::Hybrid(op, previous)]
    }
    pub fn hybrid_finished(&mut self, result: Result<HybridReport, String>) {
        let l = self.state.lang;
        let h = &mut self.state.hybrid;
        h.picked = None;
        let op = h.running.take();
        match result {
            Ok(report) => {
                h.report = Some(report);
                h.message = match op {
                    Some(HybridOp::Backup) => Some(l.pick(["boot 备份已回读校验", "boot 備份已回讀校驗", "Boot backup verified"]).into()),
                    Some(HybridOp::Install | HybridOp::Restore) => Some(l.pick(["写入后已回读校验，未重启", "寫入後已回讀校驗，未重新啟動", "Write verified. No reboot requested."]).into()),
                    _ => None,
                };
            }
            Err(why) => { h.report = None; h.message = Some(why); }
        }
        self.refresh();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    fn stock() -> HybridReport {
        HybridReport { slot: Slot::A, version: Some(REQUIRED_OS.into()), image: ImageState::Stock,
            backup_access: BackupAccess::Writable,
            sha: "5909e48f36d861f3".into(), backup: LocalFile::Missing, package: LocalFile::Valid, blocked: None }
    }
    #[test]
    fn any_measured_boot_can_be_backed_up_to_a_writable_destination() {
        let mut report = stock();
        for image in [ImageState::Stock, ImageState::SharedOs4, ImageState::StockV7, ImageState::StockOs1, ImageState::Skkk, ImageState::Other] {
            report.image = image;
            for access in [BackupAccess::ReadOnly, BackupAccess::Unknown, BackupAccess::Writable] {
                report.backup_access = access;
                for state in [LocalFile::Missing, LocalFile::Valid, LocalFile::Invalid, LocalFile::Unavailable] {
                    report.backup = state;
                    assert!(report.allows(HybridOp::Inspect));
                    assert_eq!(report.allows(HybridOp::Backup),
                        state == LocalFile::Missing && access == BackupAccess::Writable);
                }
            }
        }
    }
    #[test]
    fn direct_profiles_can_never_enable_the_legacy_installer() {
        use ImageState::*;
        let mut report = stock();
        for image in [SharedOs4, StockV7, StockOs1, Skkk, Test5, Test5V7, Haydn, Other] {
            report.image = image;
            report.backup = LocalFile::Missing;
            assert_eq!(report.allows(HybridOp::Backup), matches!(image, SharedOs4 | StockV7 | StockOs1 | Skkk | Other));
            report.backup = LocalFile::Valid;
            for op in [HybridOp::Install, HybridOp::Restore, HybridOp::Backup] {
                assert!(!report.allows(op));
            }
        }
    }
    #[test]
    fn model_signature_and_version_never_authorize_partition_writes() {
        use ImageState::*;
        let mut report = stock();
        report.backup = LocalFile::Valid;
        for image in [Stock, SharedOs4, StockV7, StockOs1, Skkk, Test4, Test5, Test5V7, Haydn, Other] {
            report.image = image;
            for open in [true, false] {
                assert!(report.allows_in(HybridOp::Inspect, true, open));
                assert!(!report.allows_in(HybridOp::Install, true, open));
                assert!(!report.allows_in(HybridOp::Restore, true, open));
            }
        }
        report.image = Haydn;
        report.backup = LocalFile::Missing;
        assert!(!report.allows_in(HybridOp::Backup, true, true));
    }
    #[test]
    fn haydn_hybrid_requires_original_and_fresh_confirmation() {
        let f = fonts();
        let i = DeviceInfo { codename: "haydn".into(), slot: Some(Slot::A), ..info() };
        for lang in Lang::ALL { for dark in [false, true] {
            let mut a = App::new(Screen::Home, 1080, 2400, 2.75);
            a.take_settings(None, Some(lang)); a.state.dark = dark;
            assert_eq!(tap(&mut a, &f, &i, Action::Open(Screen::Hybrid)), vec![Effect::Hybrid(HybridOp::Inspect, None)]);
            a.back(1); assert_eq!(a.screen(), Screen::Hybrid);
            assert!(a.confirmed(Confirm::Hybrid(HybridOp::Install), 1).is_empty());
            let mut r = stock();
            a.hybrid_finished(Ok(r.clone()));
            assert!(a.frame(&f,&i).hits.iter().all(|h| h.action != Action::ChooseHybrid(HybridOp::Install)));
            tap(&mut a,&f,&i,Action::ChooseHybrid(HybridOp::Backup));
            assert!(a.confirmed(Confirm::Hybrid(HybridOp::Install), 1).is_empty());
            assert_eq!(swipe(&mut a, &f, &i, Confirm::Hybrid(HybridOp::Backup)), vec![Effect::Hybrid(HybridOp::Backup, Some(r.clone()))]);
            r.backup = LocalFile::Valid;
            a.hybrid_finished(Ok(r.clone()));
            assert!(a.confirmed(Confirm::Hybrid(HybridOp::Install), 10).is_empty());
            tap(&mut a,&f,&i,Action::ChooseHybrid(HybridOp::Install));
            a.tick(2500);
            let mut screen = Canvas::new(1080, 2400);
            a.compose(&mut screen, &f, &i, "12:00", 2500); a.tick(4200); a.compose(&mut screen,&f,&i,"12:00",4200);
            if let Some(dir) = std::env::var_os("HAYDN_UI_PREVIEWS") && lang == Lang::Hans {
                screen.write_png(std::fs::File::create(std::path::Path::new(&dir).join(if dark {"hybrid-dark.png"} else {"hybrid.png"})).unwrap()).unwrap();
            }
            assert_eq!(swipe(&mut a,&f,&i,Confirm::Hybrid(HybridOp::Install)), vec![Effect::Hybrid(HybridOp::Install, Some(r.clone()))]);
            assert!(a.confirmed(Confirm::Hybrid(HybridOp::Install), 11).is_empty());
            r.image = ImageState::Test4; r.package = LocalFile::Missing;
            a.hybrid_finished(Ok(r.clone()));
            tap(&mut a,&f,&i,Action::ChooseHybrid(HybridOp::Restore));
            assert_eq!(swipe(&mut a,&f,&i,Confirm::Hybrid(HybridOp::Restore)), vec![Effect::Hybrid(HybridOp::Restore, Some(r))]);
            a.hybrid_finished(Err("verification failed".into()));
            assert!(a.state.hybrid.report.is_none()); assert!(a.state.hybrid.picked.is_none());
            assert!(a.confirmed(Confirm::Hybrid(HybridOp::Restore), 20).is_empty());
        }}
    }
    #[test]
    fn haydn_hybrid_unknown_version_or_wrong_input_never_enables_writes() {
        let mut r=stock(); r.backup=LocalFile::Valid; r.image=ImageState::Test4;
        assert!(!r.allows(HybridOp::Backup));
        for v in [None,Some("OS4.0.32.0.XEOCNXM".to_string()),Some("OS4.0.31".to_string())] {
            r.version = v; assert!(!r.allows(HybridOp::Install) && !r.allows(HybridOp::Restore));
        }
        r.version=Some(REQUIRED_OS.into()); r.blocked=Some("update".into());
        assert!(!r.allows(HybridOp::Install) && !r.allows(HybridOp::Restore));
        r.blocked=None; r.image=ImageState::Other;
        assert!(!r.allows(HybridOp::Install) && !r.allows(HybridOp::Restore));
        r.image=ImageState::Stock; r.backup=LocalFile::Unavailable;
        assert!(!r.allows(HybridOp::Backup) && !r.allows(HybridOp::Install));
        r.image=ImageState::Test4; r.backup=LocalFile::Invalid;
        assert!(!r.allows(HybridOp::Install) && !r.allows(HybridOp::Restore));
    }
}
