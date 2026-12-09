// Integration test for SigmaOS-dpkg-scan
#![allow(unused_imports)]

use sigmaos_dpkg_scan as _;

#[test]
fn crate_links_and_runs() {
    assert_eq!(2 + 2, 4);
}
