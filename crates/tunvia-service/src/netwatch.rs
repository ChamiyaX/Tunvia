// SPDX-License-Identifier: GPL-3.0-or-later
//! What Windows says about the network: default route, other VPNs, sharing and changes.
use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use tokio::sync::mpsc::UnboundedSender;
use tunvia_core::config::TUN_NAME;
use tunvia_core::problem::ProblemKind;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, GetBestRoute2, GetIfEntry2, GetIpInterfaceEntry, NotifyIpInterfaceChange, MIB_IF_ROW2,
    MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_INET};

const IF_TYPE_PROP_VIRTUAL: u32 = 53;
const IF_TYPE_TUNNEL: u32 = 131;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultRoute {
    pub alias: String,
    pub description: String,
    pub if_type: u32,
    pub forwarding: bool,
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// The interface that would carry traffic to the internet, or None when there is none.
pub fn default_route() -> Option<DefaultRoute> {
    route_for(AF_INET).or_else(|| route_for(AF_INET6))
}

fn route_for(family: u16) -> Option<DefaultRoute> {
    // SAFETY: every structure is plain data, zeroed first and filled in by Windows.
    unsafe {
        let mut target: SOCKADDR_INET = zeroed();
        target.si_family = family;
        if family == AF_INET {
            target.Ipv4.sin_addr.S_un.S_addr = u32::from_ne_bytes([1, 1, 1, 1]);
        } else {
            target.Ipv6.sin6_addr.u.Byte = std::net::Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111).octets();
        }
        let mut route: MIB_IPFORWARD_ROW2 = zeroed();
        let mut source: SOCKADDR_INET = zeroed();
        if GetBestRoute2(null_mut(), 0, null(), &target, 0, &mut route, &mut source) != 0 {
            return None;
        }
        let mut row: MIB_IF_ROW2 = zeroed();
        row.InterfaceLuid = route.InterfaceLuid;
        if GetIfEntry2(&mut row) != 0 {
            return None;
        }
        let mut ip: MIB_IPINTERFACE_ROW = zeroed();
        ip.Family = family;
        ip.InterfaceLuid = route.InterfaceLuid;
        let forwarding = GetIpInterfaceEntry(&mut ip) == 0 && ip.ForwardingEnabled;
        Some(DefaultRoute {
            alias: text(&row.Alias),
            description: text(&row.Description),
            if_type: row.Type,
            forwarding,
        })
    }
}

/// Reasons not to start at all. `route` is None when there is no default route.
pub fn blocking_problem(route: Option<&DefaultRoute>) -> Option<ProblemKind> {
    let Some(r) = route else { return Some(ProblemKind::NoInternet) };
    if r.alias == TUN_NAME {
        return None;
    }
    let words = format!("{} {}", r.alias, r.description).to_lowercase();
    let vpn_word = ["wireguard", "wintun", "tap-windows", "openvpn", "tailscale", "zerotier", "vpn", "sing-tun"]
        .iter()
        .any(|w| words.contains(w));
    if matches!(r.if_type, IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL) || vpn_word {
        return Some(ProblemKind::OtherVpn);
    }
    r.forwarding.then_some(ProblemKind::SharingConflict)
}

/// A local proxy needs only a way out: another VPN or a hotspot does not get in its way.
pub fn blocking_problem_for_proxy(route: Option<&DefaultRoute>) -> Option<ProblemKind> {
    route.is_none().then_some(ProblemKind::NoInternet)
}

/// Sends a message whenever an IP interface changes, until dropped.
pub struct Watch {
    handle: HANDLE,
    context: *mut UnboundedSender<()>,
}

// SAFETY: the handle and context are only touched again in Drop.
unsafe impl Send for Watch {}

unsafe extern "system" fn changed(context: *const c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) {
    // SAFETY: `context` is the boxed sender, which outlives the registration.
    let tx = unsafe { &*context.cast::<UnboundedSender<()>>() };
    let _ = tx.send(());
}

impl Watch {
    pub fn start(tx: UnboundedSender<()>) -> std::io::Result<Self> {
        let context = Box::into_raw(Box::new(tx));
        let mut handle: HANDLE = null_mut();
        // SAFETY: the context stays valid until CancelMibChangeNotify2 has returned.
        let code = unsafe { NotifyIpInterfaceChange(AF_UNSPEC, Some(changed), context.cast(), false, &mut handle) };
        if code != 0 {
            // SAFETY: registration failed, so nothing else holds the pointer.
            drop(unsafe { Box::from_raw(context) });
            return Err(std::io::Error::from_raw_os_error(code as i32));
        }
        Ok(Self { handle, context })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: cancelling waits for running callbacks, after which the box can go.
        unsafe {
            CancelMibChangeNotify2(self.handle);
            drop(Box::from_raw(self.context));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(alias: &str, description: &str, if_type: u32, forwarding: bool) -> DefaultRoute {
        DefaultRoute { alias: alias.into(), description: description.into(), if_type, forwarding }
    }

    #[test]
    fn problems() {
        assert_eq!(blocking_problem(None), Some(ProblemKind::NoInternet));
        assert_eq!(blocking_problem(Some(&route("Wi-Fi", "Intel(R) Wi-Fi 6", 71, false))), None);
        let shared = route("Wi-Fi", "Intel(R) Wi-Fi 6", 71, true);
        assert_eq!(blocking_problem(Some(&shared)), Some(ProblemKind::SharingConflict));
        for r in [
            route("Tailscale", "Tailscale Tunnel", 53, false),
            route("Ethernet 3", "TAP-Windows Adapter V9", 6, false),
            route("wg0", "WireGuard Tunnel", 53, false),
        ] {
            assert_eq!(blocking_problem(Some(&r)), Some(ProblemKind::OtherVpn));
        }
        assert_eq!(blocking_problem(Some(&route(TUN_NAME, "sing-tun Tunnel", 53, false))), None);
        // A dial-up broadband link is a normal connection.
        assert_eq!(blocking_problem(Some(&route("Broadband", "PPPoE", 23, false))), None);
    }

    #[test]
    fn reads_this_pc() {
        let _ = default_route();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        drop(Watch::start(tx).unwrap());
    }
}
