// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use dns_over_tls::{validate_server, TlsMode};

#[test]
fn validate_server_and_tls_mode_parse() {
    // Arrange & Act & Assert
    assert!(validate_server("1.1.1.1#one.one.one.one").is_ok());
    assert!(validate_server("").is_err());
    assert_eq!(TlsMode::parse("yes").unwrap().as_str(), "yes");
    assert!(TlsMode::parse("bogus").is_err());
}
