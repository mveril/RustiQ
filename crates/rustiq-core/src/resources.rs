//! Execution-resource discovery and policy for scientific calculations.
//!
//! This module owns machine-dependent decisions used by the scientific core.
//! Configuration types remain independent of operating-system and container
//! resource discovery.

use bytesize::ByteSize;

use crate::config::MemoryLimit;

const FALLBACK_MEMORY_LIMIT: u64 = 512 * 1024 * 1024;

/// Available memory could not be determined for a percentage budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("could not determine available memory for a {percentage}% memory limit. Set a fixed byte limit or use \"auto\"")]
pub struct MemoryDiscoveryError {
    /// Requested integer percentage.
    pub percentage: u8,
}

pub(crate) fn resolve_memory_limit(limit: MemoryLimit) -> Result<ByteSize, MemoryDiscoveryError> {
    resolve_with(limit, available_memory)
}

fn resolve_with(
    limit: MemoryLimit,
    discover: impl FnOnce() -> Option<u64>,
) -> Result<ByteSize, MemoryDiscoveryError> {
    match limit {
        MemoryLimit::Auto => Ok(from_available_memory(discover())),
        MemoryLimit::Fixed(value) => Ok(value),
        MemoryLimit::Percentage(percentage) => {
            let percentage = percentage.get();
            let available = discover().ok_or(MemoryDiscoveryError { percentage })?;
            let percentage = u64::from(percentage);
            // Split the quotient and remainder so multiplication cannot overflow.
            let bytes = (available / 100) * percentage + (available % 100) * percentage / 100;
            Ok(ByteSize::b(bytes.min(isize::MAX as u64)))
        }
    }
}

pub(crate) fn automatic_memory_limit() -> ByteSize {
    from_available_memory(available_memory())
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) enum TestMemory {
    System,
    Unavailable,
    Available(u64),
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static TEST_AVAILABLE_MEMORY: std::cell::Cell<TestMemory> = const {
        std::cell::Cell::new(TestMemory::System)
    };
}

fn available_memory() -> Option<u64> {
    #[cfg(test)]
    match TEST_AVAILABLE_MEMORY.get() {
        TestMemory::System => {}
        TestMemory::Unavailable => return None,
        TestMemory::Available(bytes) => return Some(bytes),
    }
    discover_available_memory()
}

#[cfg(target_family = "wasm")]
fn discover_available_memory() -> Option<u64> {
    // WebAssembly does not expose a portable host or cgroup memory query.
    None
}

#[cfg(not(target_family = "wasm"))]
fn discover_available_memory() -> Option<u64> {
    use sysinfo::{
        get_current_pid, MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate, RefreshKind,
        System,
    };

    let mut system = System::new_with_specifics(
        RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
    )
    .ok()?;
    // A successful System construction can still leave RAM counters unset.
    if system.total_memory() == 0 {
        return None;
    }
    let host_available = system.available_memory();

    let cgroup_available = get_current_pid().ok().and_then(|pid| {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            false,
            ProcessRefreshKind::nothing(),
        );
        system
            .process(pid)
            .and_then(sysinfo::Process::cgroup_limits)
            .map(|limits| limits.free_memory)
    });

    Some(effective_available_memory(host_available, cgroup_available))
}

#[cfg(any(not(target_family = "wasm"), test))]
fn effective_available_memory(host: u64, cgroup: Option<u64>) -> u64 {
    cgroup.map_or(host, |available| host.min(available))
}

fn from_available_memory(available: Option<u64>) -> ByteSize {
    let bytes = available.map_or(FALLBACK_MEMORY_LIMIT, |bytes| bytes / 2);
    ByteSize::b(bytes.min(isize::MAX as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_family = "wasm")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn wasm_memory_discovery_is_unavailable() {
        use crate::config::MemoryPercentage;

        assert_eq!(discover_available_memory(), None);
        assert_eq!(
            resolve_memory_limit(MemoryLimit::Auto).unwrap().as_u64(),
            FALLBACK_MEMORY_LIMIT
        );
        assert_eq!(
            resolve_memory_limit(MemoryLimit::Fixed(ByteSize::b(513)))
                .unwrap()
                .as_u64(),
            513
        );
        let percentage = MemoryPercentage::new(75).unwrap();
        assert_eq!(
            resolve_memory_limit(MemoryLimit::Percentage(percentage)),
            Err(MemoryDiscoveryError { percentage: 75 })
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn automatic_memory_uses_half_available_bytes_and_safe_fallback() {
        for (input, expected) in [
            (Some(4 * 1024 * 1024), 2 * 1024 * 1024),
            (Some(1), 0),
            (Some(0), 0),
            (None, FALLBACK_MEMORY_LIMIT),
            (Some(u64::MAX), isize::MAX as u64),
        ] {
            assert_eq!(from_available_memory(input).as_u64(), expected);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn percentages_use_effective_availability_and_round_down() {
        use crate::config::MemoryPercentage;

        let percentage = |value| MemoryLimit::Percentage(MemoryPercentage::new(value).unwrap());
        for (host, cgroup, percent, expected) in [
            (20 << 20, None, 75, 15 << 20),
            (40 << 20, Some(20 << 20), 75, 15 << 20),
            (20 << 20, Some(40 << 20), 75, 15 << 20),
            (20 << 20, Some(0), 75, 0),
            (1, None, 75, 0),
            (3, None, 75, 2),
            (u64::MAX, None, 100, isize::MAX as u64),
            (u64::MAX, None, 1, (u64::MAX / 100).min(isize::MAX as u64)),
        ] {
            let discover = || Some(effective_available_memory(host, cgroup));
            assert_eq!(
                resolve_with(percentage(percent), discover)
                    .unwrap()
                    .as_u64(),
                expected
            );
            assert_eq!(
                resolve_with(percentage(50), discover),
                resolve_with(MemoryLimit::Auto, discover)
            );
        }
        assert_eq!(
            resolve_with(percentage(75), || None),
            Err(MemoryDiscoveryError { percentage: 75 })
        );
        assert_eq!(
            resolve_with(MemoryLimit::Auto, || None).unwrap().as_u64(),
            FALLBACK_MEMORY_LIMIT
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn fixed_memory_limit_is_preserved_exactly() {
        assert_eq!(
            resolve_with(MemoryLimit::Fixed(ByteSize::b(513)), || panic!(
                "fixed budget must skip discovery"
            ))
            .unwrap()
            .as_u64(),
            513
        );
    }
}
