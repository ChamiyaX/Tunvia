// SPDX-License-Identifier: GPL-3.0-or-later
use serde::{Deserialize, Serialize};

/// Everything that can be shown to the user as a problem (SPEC 6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProblemKind {
    NoInternet,
    ServerUnreachable,
    SubscriptionExpired,
    ClockWrong,
    SharingConflict,
    OtherVpn,
    TunnelNotCarryingTraffic,
    CoreBlocked,
    ServiceMissing,
    CoreCrashed,
    /// Another program uses the local proxy port.
    PortInUse,
}

/// Largest clock difference that is still fine.
pub const MAX_CLOCK_SKEW_SECS: i64 = 90;

pub fn clock_is_wrong(local_unix: i64, server_unix: i64) -> bool {
    local_unix.saturating_sub(server_unix).saturating_abs() > MAX_CLOCK_SKEW_SECS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_limit() {
        assert!(!clock_is_wrong(1000, 1090));
        assert!(clock_is_wrong(1000, 1091));
        assert!(clock_is_wrong(1600, 1000));
        assert!(clock_is_wrong(i64::MIN, i64::MAX));
    }
}
