use super::{Reuse, keep_bytes, kb_to_bytes};

#[test]
fn a_container_past_the_bound_starts_empty_one_under_keeps_its_room() {
    assert_eq!(kb_to_bytes(64), 64 << 10);
    let bound = keep_bytes();
    let mut small: Vec<u8> = Vec::with_capacity(bound / 2);
    small.push(1);
    small.reuse();
    assert!(small.is_empty() && small.capacity() >= bound / 2);
    let mut large: Vec<u8> = Vec::with_capacity(bound + 1);
    large.push(1);
    large.reuse();
    assert_eq!(large.capacity(), 0);
}
