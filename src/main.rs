#![forbid(unsafe_code)]
//! SigmaOS-dns-over-tls — DoT management via systemd-resolved.
//!
//! Commands:
//!   global                          Show managed global config
//!   set-global SERVERS... --tls MODE [--dnssec MODE] [--reload]
//!   clear-global [--reload]         Remove managed drop-in
//!   link LINK dns SERVERS...       Per-link DNS servers
//!   link LINK tls MODE             Per-link DNSOverTLS
//!   link LINK dnssec MODE          Per-link DNSSEC
//!   status [LINK]                  resolvectl status
//!
//! Env: SIGMAOS_RESOLVED_CONF_D, SIGMAOS_RESOLVECTL, SIGMAOS_RESOLVED_BIN.

use std::process::ExitCode;

use dns_over_tls::{DnssecMode, Dotls, TlsMode};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-dns-over-tls: {msg}");
    ExitCode::FAILURE
}

const USAGE: &str = "usage: sigmaos-dns-over-tls <command>\n\
         \n\
         commands:\n\
         \x20 global\n\
         \x20 set-global SERVERS... [--tls no|opportunistic|yes] [--dnssec no|allow-downgrade|yes] [--reload]\n\
         \x20 clear-global [--reload]\n\
         \x20 link LINK dns SERVERS...\n\
         \x20 link LINK tls no|opportunistic|yes\n\
         \x20 link LINK dnssec no|allow-downgrade|yes\n\
         \x20 status [LINK]";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn tls_mode(s: &str) -> Result<TlsMode, ExitCode> {
    TlsMode::parse(s).map_err(fail)
}

fn dnssec_mode(s: &str) -> Result<DnssecMode, ExitCode> {
    Ok(match s {
        "no" => DnssecMode::No,
        "yes" => DnssecMode::Yes,
        _ => DnssecMode::AllowDowngrade,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        help();
    }
    let d = Dotls::new();
    let has_flag = |f: &str| args.iter().any(|a| a == f);
    let opt = |f: &str| -> Option<String> {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };

    match args[0].as_str() {
        "global" => match d.global_config() {
            Ok(cfg) => {
                println!(
                    "DNS: {}",
                    if cfg.servers.is_empty() {
                        "(unset)".into()
                    } else {
                        cfg.servers.join(" ")
                    }
                );
                println!(
                    "DNSOverTLS: {}",
                    cfg.tls.map(|t| t.as_str()).unwrap_or("(unset)")
                );
                println!(
                    "DNSSEC: {}",
                    cfg.dnssec.map(|s| s.as_str()).unwrap_or("(unset)")
                );
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        "set-global" => {
            let mut servers = Vec::new();
            for a in &args[1..] {
                if a.starts_with("--") {
                    break;
                }
                servers.push(a.clone());
            }
            if servers.is_empty() {
                usage();
            }
            let tls = match opt("--tls") {
                Some(m) => match tls_mode(&m) {
                    Ok(t) => t,
                    Err(c) => return c,
                },
                None => TlsMode::Opportunistic,
            };
            let dnssec = opt("--dnssec").map(|m| dnssec_mode(&m));
            let dnssec = match dnssec {
                Some(Ok(d)) => Some(d),
                Some(Err(c)) => return c,
                None => None,
            };
            match d.set_global(&servers, tls, dnssec) {
                Ok(()) => {
                    println!(
                        "global DoT config written ({} servers, tls={})",
                        servers.len(),
                        tls.as_str()
                    );
                    if has_flag("--reload") {
                        match d.reload() {
                            Ok(()) => println!("systemd-resolved reloaded"),
                            Err(e) => return fail(e),
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "clear-global" => match d.clear_global() {
            Ok(true) => {
                println!("managed drop-in removed");
                if has_flag("--reload") {
                    match d.reload() {
                        Ok(()) => println!("systemd-resolved reloaded"),
                        Err(e) => return fail(e),
                    }
                }
                ExitCode::SUCCESS
            }
            Ok(false) => {
                println!("no managed config");
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        "link" => {
            let Some(link) = args.get(1) else { usage() };
            match args.get(2).map(String::as_str) {
                Some("dns") => {
                    let servers: Vec<String> = args[3..].to_vec();
                    if servers.is_empty() {
                        usage();
                    }
                    match d.set_link_dns(link, &servers) {
                        Ok(()) => {
                            println!("{link}: DNS set");
                            ExitCode::SUCCESS
                        }
                        Err(e) => fail(e),
                    }
                }
                Some("tls") => {
                    let Some(mode) = args.get(3) else { usage() };
                    match tls_mode(mode) {
                        Ok(t) => match d.set_link_tls(link, t) {
                            Ok(()) => {
                                println!("{link}: DNSOverTLS={}", t.as_str());
                                ExitCode::SUCCESS
                            }
                            Err(e) => fail(e),
                        },
                        Err(c) => c,
                    }
                }
                Some("dnssec") => {
                    let Some(mode) = args.get(3) else { usage() };
                    match dnssec_mode(mode) {
                        Ok(m) => match d.set_link_dnssec(link, m) {
                            Ok(()) => {
                                println!("{link}: DNSSEC={}", m.as_str());
                                ExitCode::SUCCESS
                            }
                            Err(e) => fail(e),
                        },
                        Err(c) => c,
                    }
                }
                _ => usage(),
            }
        }
        "status" => match d.status(args.get(1).map(String::as_str)) {
            Ok(out) => {
                print!("{out}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        _ => usage(),
    }
}
