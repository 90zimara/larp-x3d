#[test]
fn an_asked_adapter_is_found_by_index_or_name() {
    use super::adapter_named;
    let discrete = "NVIDIA GeForce RTX 4060 Laptop GPU";
    let igpu = "Intel(R) UHD Graphics";
    assert!(adapter_named("1", 1, discrete));
    assert!(!adapter_named("1", 0, igpu));
    assert!(adapter_named("rtx", 1, discrete));
    assert!(!adapter_named("rtx", 0, igpu));
    assert!(adapter_named("intel", 0, igpu));
    assert!(!adapter_named("", 0, igpu));
}
