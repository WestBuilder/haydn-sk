//! Decide all boot targets before any partition is written.
//! Equal digests mean equal complete, fixed-size images.
//! `stock[i]` says whether the slot currently holds a supported OS4 stock boot.
pub fn targets_for_next(before: &[String; 2], after: &[String; 2], sk: &str, stock: &[bool; 2], next: Option<usize>) -> Result<[bool; 2], usize> {
    let mut write = [false; 2];
    for i in 0..2 {
        if after[i] == sk { continue; }
        if after[i] == before[i] {
            // Untouched slots are left alone. Only the next boot slot holding a
            // supported stock boot is also restored, so both slots carry SK.
            if next == Some(i) && stock[i] { write[i] = true; }
            continue;
        }
        // Only slots the ZIP actually rewrote are checked strictly.
        if !stock[i] { return Err(i); }
        write[i] = true;
    }
    Ok(write)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair(a: &str, b: &str) -> [String; 2] { [a.into(), b.into()] }
    #[test]
    fn both_overwritten_slots_are_restored() {
        assert_eq!(targets_for_next(&pair("sk", "old"), &pair("stock", "stock"), "sk", &[true, true], None), Ok([true, true]));
    }
    #[test]
    fn unchanged_other_slot_is_left_alone() {
        assert_eq!(targets_for_next(&pair("sk", "other"), &pair("stock", "other"), "sk", &[true, false], None), Ok([true, false]));
    }
    #[test]
    fn same_sk_needs_no_writes() {
        assert_eq!(targets_for_next(&pair("sk", "old"), &pair("sk", "sk"), "sk", &[true, false], None), Ok([false, false]));
    }
    #[test]
    fn changed_unknown_slot_rejects_whole_plan() {
        assert_eq!(targets_for_next(&pair("sk", "old"), &pair("stock", "unknown"), "sk", &[true, false], None), Err(1));
    }
    #[test]
    fn changed_unknown_current_slot_is_rejected() {
        assert_eq!(targets_for_next(&pair("sk", "other"), &pair("unknown", "other"), "sk", &[false, false], None), Err(0));
    }
    #[test]
    fn retry_after_first_slot_success_only_writes_remaining_slot() {
        assert_eq!(targets_for_next(&pair("sk", "old"), &pair("sk", "stock"), "sk", &[true, true], None), Ok([false, true]));
    }
    #[test]
    fn shortened_stock_fingerprint_never_matches() {
        assert_eq!(targets_for_next(&pair("sk", "old"), &pair("stoc", "old"), "sk", &[false, false], None), Err(0));
    }
    #[test]
    fn next_slot_unchanged_stock_is_also_restored() {
        assert_eq!(targets_for_next(&pair("sk", "stock"), &pair("stock", "stock"), "sk", &[true, true], Some(1)), Ok([true, true]));
    }
    #[test]
    fn next_slot_unchanged_unknown_boot_is_left_alone() {
        assert_eq!(targets_for_next(&pair("sk", "other"), &pair("stock", "other"), "sk", &[true, false], Some(1)), Ok([true, false]));
    }
    #[test]
    fn next_slot_exact_sk_needs_no_duplicate_write() {
        assert_eq!(targets_for_next(&pair("sk", "old"), &pair("stock", "sk"), "sk", &[true, true], Some(1)), Ok([true, false]));
    }
    #[test]
    fn next_slot_unsupported_stock_is_not_written() {
        assert_eq!(targets_for_next(&pair("sk", "stock"), &pair("stock", "stock"), "sk", &[true, false], Some(1)), Ok([true, false]));
    }
}