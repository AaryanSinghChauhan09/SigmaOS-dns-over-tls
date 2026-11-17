//! Integration tests for SigmaOS-dns-over-tls.

use sigmaos_dns_over_tls_lib::Component;

#[test]
fn component_initialises_and_runs() {
    let mut c = Component::new();
    c.init().expect("init should succeed");
    c.run().expect("run should succeed after init");
}
