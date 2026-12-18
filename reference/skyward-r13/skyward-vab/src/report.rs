use crate::{BootSlots, Slot};

/// Partial observations are useful for display, never for switching.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotReport {
    pub next: Option<Slot>,
    pub bootable: [Option<bool>; 2],
    pub successful: [Option<bool>; 2],
    pub source: &'static str,
}

impl SlotReport {
    pub fn complete(self) -> Option<BootSlots> {
        Some(BootSlots {
            active: self.next?,
            bootable: [self.bootable[0]?, self.bootable[1]?],
            successful: [self.successful[0]?, self.successful[1]?],
        })
    }
}

impl From<BootSlots> for SlotReport {
    fn from(slots: BootSlots) -> Self {
        Self { next: Some(slots.active), bootable: slots.bootable.map(Some), successful: slots.successful.map(Some), source: "Boot HAL" }
    }
}
