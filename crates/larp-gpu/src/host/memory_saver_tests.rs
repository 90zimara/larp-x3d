use super::idle_ms_for;

#[test]
fn the_saver_halves_the_idle_time_but_not_the_low_ram_floor() {
    const GIB: u64 = 1 << 30;
    assert_eq!([idle_ms_for(Some(16 * GIB), false), idle_ms_for(Some(16 * GIB), true)], [10_000, 5_000]);
    assert_eq!([idle_ms_for(Some(3 * GIB), false), idle_ms_for(Some(3 * GIB), true)], [5_000, 3_000]);
    assert_eq!([idle_ms_for(Some(GIB), false), idle_ms_for(Some(GIB), true)], [2_000, 2_000]);
    assert_eq!(idle_ms_for(None, true), 5_000);
}
