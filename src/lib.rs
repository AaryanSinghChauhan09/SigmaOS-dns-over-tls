#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-dns-over-tls: real DNS-over-TLS management via systemd-resolved.
//!
//! Global settings are written as a drop-in under
//! `/etc/systemd/resolved.conf.d/` (`SIGMAOS_RESOLVED_CONF_D` override)
//! — never editing the vendor `resolved.conf`. Per-link settings go
//! through `resolvectl dns`/`dnsovertls`/`dnssec`
//! (`SIGMAOS_RESOLVECTL` override). Status is read from
//! `resolvectl status`.

use std::fmt;
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug)]
pub enum DotlsError {
    Io(std::io::Error),
    Backend { tool: &'static str, stderr: String },
    InvalidServer(String),
    InvalidMode(String),
}

impl fmt::Display for DotlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::Backend { tool, stderr } => write!(f, "{tool}: {}", stderr.trim()),
            Self::InvalidServer(s) => write!(f, "invalid DNS server {s:?}"),
            Self::InvalidMode(m) => write!(f, "invalid DoT mode {m:?}"),
        }
    }
}

impl std::error::Error for DotlsError {}

impl From<std::io::Error> for DotlsError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// DNS-over-TLS mode (matches resolved.conf `DNSOverTLS=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsMode {
    /// `no` — plain DNS only.
    No,
    /// `opportunistic` — TLS when available, fallback to plain.
    Opportunistic,
    /// `yes` — TLS required.
    Yes,
}

impl TlsMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::No => "no",
            Self::Opportunistic => "opportunistic",
            Self::Yes => "yes",
        }
    }

    pub fn parse(s: &str) -> Result<Self, DotlsError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "no" => Ok(Self::No),
            "opportunistic" => Ok(Self::Opportunistic),
            "yes" => Ok(Self::Yes),
            other => Err(DotlsError::InvalidMode(other.to_string())),
        }
    }
}

/// DNSSEC mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnssecMode {
    No,
    AllowDowngrade,
    Yes,
}

impl DnssecMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::No => "no",
            Self::AllowDowngrade => "allow-downgrade",
            Self::Yes => "yes",
        }
    }
}

/// Loose validation: IPv4, IPv6 literal, or `host#name` DoT syntax.
pub fn validate_server(server: &str) -> Result<(), DotlsError> {
    let s = server.trim();
    if s.is_empty() || s.len() > 253 || s.chars().any(char::is_whitespace) {
        return Err(DotlsError::InvalidServer(server.to_string()));
    }
    // Accept IP literals and hostnames (with optional #sni).
    let host = s.split('#').next().unwrap_or("");
    if host.parse::<std::net::IpAddr>().is_ok() || host.contains('.') {
        return Ok(());
    }
    if !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        Ok(())
    } else {
        Err(DotlsError::InvalidServer(server.to_string()))
    }
}

/// Parsed contents of the managed resolved.conf drop-in.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GlobalConfig {
    /// `DNS=` servers.
    pub servers: Vec<String>,
    /// `DNSOverTLS=` mode.
    pub tls: Option<TlsMode>,
    /// `DNSSEC=` mode.
    pub dnssec: Option<DnssecMode>,
}

/// DNS-over-TLS backend.
pub struct Dotls {
    conf_d: PathBuf,
    resolvectl: PathBuf,
    resolved_bin: PathBuf,
}

impl Dotls {
    pub fn new() -> Self {
        Self {
            conf_d: std::env::var_os("SIGMAOS_RESOLVED_CONF_D")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/etc/systemd/resolved.conf.d")),
            resolvectl: std::env::var_os("SIGMAOS_RESOLVECTL")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("resolvectl")),
            resolved_bin: std::env::var_os("SIGMAOS_RESOLVED_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("systemctl")),
        }
    }

    /// Path of the SigmaOS managed drop-in.
    pub fn dropin_path(&self) -> PathBuf {
        self.conf_d.join("sigmaos-dns.conf")
    }

    /// Parse the managed drop-in into a [`GlobalConfig`].
    pub fn global_config(&self) -> Result<GlobalConfig, DotlsError> {
        let path = self.dropin_path();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(GlobalConfig::default())
            }
            Err(e) => return Err(e.into()),
        };
        let mut cfg = GlobalConfig::default();
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
                continue;
            }
            let Some((k, v)) = t.split_once('=') else {
                continue;
            };
            match k.trim() {
                "DNS" => {
                    cfg.servers = v.split_whitespace().map(str::to_string).collect();
                }
                "DNSOverTLS" => cfg.tls = Some(TlsMode::parse(v)?),
                "DNSSEC" => {
                    cfg.dnssec = Some(match v.trim() {
                        "no" => DnssecMode::No,
                        "yes" => DnssecMode::Yes,
                        _ => DnssecMode::AllowDowngrade,
                    })
                }
                _ => {}
            }
        }
        Ok(cfg)
    }

    /// Write the global drop-in: `DNS=` + `DNSOverTLS=` (+ `DNSSEC=`).
    pub fn set_global(
        &self,
        servers: &[String],
        tls: TlsMode,
        dnssec: Option<DnssecMode>,
    ) -> Result<(), DotlsError> {
        for s in servers {
            validate_server(s)?;
        }
        let mut text = String::from("[Resolve]\n");
        if !servers.is_empty() {
            text.push_str(&format!("DNS={}\n", servers.join(" ")));
        }
        text.push_str(&format!("DNSOverTLS={}\n", tls.as_str()));
        if let Some(d) = dnssec {
            text.push_str(&format!("DNSSEC={}\n", d.as_str()));
        }
        if let Some(p) = self.dropin_path().parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(self.dropin_path(), text)?;
        Ok(())
    }

    /// Remove the managed drop-in (revert to defaults).
    pub fn clear_global(&self) -> Result<bool, DotlsError> {
        match std::fs::remove_file(self.dropin_path()) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Run `resolvectl <args>`; returns stdout on success.
    pub fn resolvectl(&self, args: &[&str]) -> Result<String, DotlsError> {
        let out = Command::new(&self.resolvectl)
            .args(args)
            .output()
            .map_err(|_| DotlsError::Backend {
                tool: "resolvectl",
                stderr: "not found".into(),
            })?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() {
            return Err(DotlsError::Backend {
                tool: "resolvectl",
                stderr: if stderr.is_empty() { stdout } else { stderr },
            });
        }
        Ok(stdout)
    }

    /// `resolvectl dns LINK SERVERS...`
    pub fn set_link_dns(&self, link: &str, servers: &[String]) -> Result<(), DotlsError> {
        for s in servers {
            validate_server(s)?;
        }
        let mut args: Vec<&str> = vec!["dns", link];
        let refs: Vec<&str> = servers.iter().map(String::as_str).collect();
        args.extend(refs);
        self.resolvectl(&args)?;
        Ok(())
    }

    /// `resolvectl dnsovertls LINK MODE`
    pub fn set_link_tls(&self, link: &str, mode: TlsMode) -> Result<(), DotlsError> {
        self.resolvectl(&["dnsovertls", link, mode.as_str()])?;
        Ok(())
    }

    /// `resolvectl dnssec LINK MODE`
    pub fn set_link_dnssec(&self, link: &str, mode: DnssecMode) -> Result<(), DotlsError> {
        self.resolvectl(&["dnssec", link, mode.as_str()])?;
        Ok(())
    }

    /// `resolvectl status [LINK]` raw output.
    pub fn status(&self, link: Option<&str>) -> Result<String, DotlsError> {
        let mut args = vec!["status"];
        if let Some(l) = link {
            args.push(l);
        }
        self.resolvectl(&args)
    }

    /// Reload systemd-resolved after config changes.
    pub fn reload(&self) -> Result<(), DotlsError> {
        let out = Command::new(&self.resolved_bin)
            .args(["reload", "systemd-resolved"])
            .output()
            .map_err(|_| DotlsError::Backend {
                tool: "systemctl",
                stderr: "not found".into(),
            })?;
        if !out.status.success() {
            return Err(DotlsError::Backend {
                tool: "systemctl",
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
        }
        Ok(())
    }
}

impl Default for Dotls {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tls_mode_roundtrip() {
        for (s, m) in [
            ("no", TlsMode::No),
            ("opportunistic", TlsMode::Opportunistic),
            ("yes", TlsMode::Yes),
        ] {
            assert_eq!(TlsMode::parse(s).unwrap(), m);
        }
        assert!(TlsMode::parse("bogus").is_err());
    }

    #[test]
    fn test_validate_server() {
        assert!(validate_server("1.1.1.1").is_ok());
        assert!(validate_server("2606:4700:4700::1111").is_ok());
        assert!(validate_server("dns.google").is_ok());
        assert!(validate_server("one.one.one.one#cloudflare-dns.com").is_ok());
        assert!(validate_server("bad server").is_err());
        assert!(validate_server("").is_err());
    }

    #[test]
    fn test_global_config_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sigmaos-dotls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = Dotls {
            conf_d: dir.clone(),
            resolvectl: PathBuf::from("/bin/true"),
            resolved_bin: PathBuf::from("/bin/true"),
        };
        d.set_global(
            &["1.1.1.1".to_string(), "1.0.0.1".to_string()],
            TlsMode::Yes,
            Some(DnssecMode::Yes),
        )
        .unwrap();
        let cfg = d.global_config().unwrap();
        assert_eq!(cfg.servers, ["1.1.1.1", "1.0.0.1"]);
        assert_eq!(cfg.tls, Some(TlsMode::Yes));
        assert_eq!(cfg.dnssec, Some(DnssecMode::Yes));
        assert!(d.clear_global().unwrap());
        assert!(!d.clear_global().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
