use remote_pi_device::power::build_ctrl_transfer;

#[test]
fn control_transfer_matches_expected_usb_request() {
    let transfer = build_ctrl_transfer(7, true);
    assert_eq!(transfer.request_type, 0x23);
    assert_eq!(transfer.request, 0x03);
    assert_eq!(transfer.value, 8);
    assert_eq!(transfer.index, 7);
    assert_eq!(transfer.length, 0);
    assert_eq!(transfer.timeout, 5_000);
    assert!(transfer.data.is_null());
}
