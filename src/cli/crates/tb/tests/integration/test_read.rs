use crate::docker::*;

#[test]
fn test_read_registered_pane() {
    let results = docker_tcb_test(&[
        &["mark", "test-read", "--pane", "$PANE1"],
        &["read", "test-read"],
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["pane"]["name"], "test-read");
    assert!(json["output"].is_string());
    assert!(json["lines"].is_number());
}
