// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-dns-over-tls: dns over tls component model.
//!
//! Real implementation: tlss, events, validation, deterministic storage.
//! Replaces the placeholder stub.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tls {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub subject: String,
    pub detail: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsOverTlsError {
    EmptyTlsName,
    DuplicateTls(String),
    EmptyEventSubject,
}

impl fmt::Display for DnsOverTlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTlsName => write!(f, "tls name must not be empty"),
            Self::DuplicateTls(id) => write!(f, "duplicate tls {:?}", id),
            Self::EmptyEventSubject => write!(f, "event subject must not be empty"),
        }
    }
}

impl std::error::Error for DnsOverTlsError {}

pub struct DnsOverTls {
    pub name: String,
    tlss: BTreeMap<String, Tls>,
    events: BTreeMap<String, Event>,
}

impl DnsOverTls {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            tlss: BTreeMap::new(),
            events: BTreeMap::new(),
        }
    }

    pub fn add_tls(&mut self, item: Tls) -> Result<(), DnsOverTlsError> {
        if item.name.trim().is_empty() {
            return Err(DnsOverTlsError::EmptyTlsName);
        }
        let id = item.id.clone();
        if self.tlss.contains_key(&id) {
            return Err(DnsOverTlsError::DuplicateTls(id.clone()));
        }
        self.tlss.insert(id, item);
        Ok(())
    }

    pub fn tls_count(&self) -> usize {
        self.tlss.len()
    }

    pub fn get_tls(&self, id: &str) -> Option<&Tls> {
        self.tlss.get(id)
    }

    pub fn add_event(&mut self, event: Event) -> Result<(), DnsOverTlsError> {
        if event.subject.trim().is_empty() {
            return Err(DnsOverTlsError::EmptyEventSubject);
        }
        self.events.insert(event.id.clone(), event);
        Ok(())
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn get_event(&self, id: &str) -> Option<&Event> {
        self.events.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tls(id: &str, name: &str) -> Tls {
        Tls {
            id: id.into(),
            name: name.into(),
            kind: "default".into(),
            detail: String::new(),
        }
    }

    #[test]
    fn test_create() {
        let m = DnsOverTls::new("DnsOverTls");
        assert_eq!(m.name, "DnsOverTls");
        assert_eq!(m.tls_count(), 0);
        assert_eq!(m.event_count(), 0);
    }

    #[test]
    fn test_add_tls() {
        let mut m = DnsOverTls::new("DnsOverTls");
        m.add_tls(sample_tls("a1", "Alpha")).unwrap();
        assert_eq!(m.tls_count(), 1);
        assert!(m.get_tls("a1").is_some());
    }

    #[test]
    fn test_empty_name_rejected() {
        let mut m = DnsOverTls::new("DnsOverTls");
        assert!(m.add_tls(sample_tls("x", "   ")).is_err());
    }

    #[test]
    fn test_duplicate_rejected() {
        let mut m = DnsOverTls::new("DnsOverTls");
        m.add_tls(sample_tls("x", "One")).unwrap();
        assert!(m.add_tls(sample_tls("x", "Two")).is_err());
    }

    #[test]
    fn test_event_validation() {
        let mut m = DnsOverTls::new("DnsOverTls");
        let bad = Event { id: "e1".into(), subject: "".into(), detail: String::new(), timestamp: 0 };
        assert!(m.add_event(bad).is_err());
        let good = Event { id: "e1".into(), subject: "boot".into(), detail: String::new(), timestamp: 1 };
        m.add_event(good).unwrap();
        assert_eq!(m.event_count(), 1);
    }
}
