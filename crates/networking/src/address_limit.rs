//! Limiting the connections of a single client address.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Counts the open connections of every address.
#[derive(Clone)]
pub struct AddressLimit {
    max: usize,
    /// Only addresses with open connections, so the size is bounded by the
    /// number of connections.
    open: Arc<Mutex<HashMap<IpAddr, usize>>>,
}

/// One of the connections allowed for an address. Dropping it frees the place.
pub struct Place {
    limit: AddressLimit,
    group: IpAddr,
}

impl AddressLimit {
    pub fn new(max: usize) -> Self {
        Self {
            max,
            open: Arc::default(),
        }
    }

    /// Returns `None` if the address already uses all its places.
    pub fn take(&self, address: IpAddr) -> Option<Place> {
        let group = group(address);
        let mut open = self.open();
        let count = open.entry(group).or_default();
        if *count >= self.max {
            return None;
        }
        *count += 1;
        Some(Place {
            limit: self.clone(),
            group,
        })
    }

    fn open(&self) -> MutexGuard<'_, HashMap<IpAddr, usize>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = self.limit.open();
        if let Some(count) = open.get_mut(&self.group) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.group);
            }
        }
    }
}

/// A single IPv6 user usually has a whole /64 network, so it counts as one
/// address.
fn group(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V4(address) => address.into(),
        IpAddr::V6(address) => {
            Ipv6Addr::from_bits(address.to_bits() & !u128::from(u64::MAX)).into()
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("an address")
    }

    #[test]
    fn places_are_limited_per_address_and_reusable() {
        let limit = AddressLimit::new(2);
        let first = limit.take(ip("10.0.0.1"));
        let second = limit.take(ip("10.0.0.1"));
        assert!(first.is_some() && second.is_some());
        assert!(limit.take(ip("10.0.0.1")).is_none());
        assert!(limit.take(ip("10.0.0.2")).is_some());

        drop(first);
        assert!(limit.take(ip("10.0.0.1")).is_some());

        drop(second);
        assert!(limit.open().is_empty(), "unused addresses are forgotten");
    }

    #[test]
    fn equivalent_addresses_share_the_limit() {
        for (a, b, same) in [
            ("2001:db8::1", "2001:db8::ffff:0:0:1", true),
            ("2001:db8::1", "2001:db8:0:1::1", false),
            ("::ffff:10.0.0.1", "10.0.0.1", true),
        ] {
            let limit = AddressLimit::new(1);
            let _first = limit.take(ip(a));
            assert_eq!(limit.take(ip(b)).is_none(), same, "{a} {b}");
        }
    }
}
