//! `/proc/net/tcp` and `/proc/net/tcp6` — the socket table.
//!
//! Phase 1 only needs one number out of it (`network.tcp_established`), but the parser is written for
//! the whole row because P2's `network connections` verb reads the same tables and the probe prints
//! them. The counters are plain file reads, so the established count may live in `snapshot`.
//!
//! Address layout is the kernel's: every 32-bit word is printed in **host byte order**, so an IPv4
//! address is four bytes little-endian (`0100007F` is 127.0.0.1) and an IPv6 address is four such
//! words in sequence. Ports are printed big-endian hex (`1F90` is 8080).

use serde_json::{json, Value};

use sysflow_core::sysfs::Sysfs;

use super::{PROC_TCP, PROC_TCP6};

/// `TCP_ESTABLISHED`, the only state `network.tcp_established` counts.
pub const STATE_ESTABLISHED: &str = "01";

/// One row of the socket table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socket {
    /// `tcp` or `tcp6`.
    pub proto: &'static str,
    pub local: String,
    pub remote: String,
    /// Two hex digits as the kernel prints them (`01`, `0A`, ...).
    pub state: String,
    pub uid: Option<u32>,
    /// Socket inode, used by P2 to map a connection back to a process.
    pub inode: Option<u64>,
}

impl Socket {
    /// Human state name, or the raw code for a state this build does not know.
    pub fn state_name(&self) -> &str {
        state_name(&self.state)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "proto": self.proto,
            "local": self.local,
            "remote": self.remote,
            "state": self.state_name(),
        })
    }
}

/// Map the kernel's two-hex-digit state to a name.
///
/// `include/net/tcp_states.h`; `0C` (`NEW_SYN_RECV`) is absent from older headers but does occur.
pub fn state_name(code: &str) -> &str {
    match code {
        "01" => "ESTABLISHED",
        "02" => "SYN_SENT",
        "03" => "SYN_RECV",
        "04" => "FIN_WAIT1",
        "05" => "FIN_WAIT2",
        "06" => "TIME_WAIT",
        "07" => "CLOSE",
        "08" => "CLOSE_WAIT",
        "09" => "LAST_ACK",
        "0A" => "LISTEN",
        "0B" => "CLOSING",
        "0C" => "NEW_SYN_RECV",
        _ => "UNKNOWN",
    }
}

/// `0100007F` -> `127.0.0.1`.
pub fn format_v4(hex: &str) -> Option<String> {
    if hex.len() != 8 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let bytes = value.to_le_bytes();
    Some(format!(
        "{}.{}.{}.{}",
        bytes[0], bytes[1], bytes[2], bytes[3]
    ))
}

/// 32 hex digits -> a compressed IPv6 literal.
///
/// Each group of eight digits is one 32-bit word in host order, which is why the bytes inside a word
/// are reversed. The longest run of at least two zero words is compressed to `::`, per RFC 5952.
pub fn format_v6(hex: &str) -> Option<String> {
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for word in 0..4 {
        let chunk = &hex[word * 8..word * 8 + 8];
        let value = u32::from_str_radix(chunk, 16).ok()?;
        bytes[word * 4..word * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut groups = [0u16; 8];
    for (index, group) in groups.iter_mut().enumerate() {
        *group = u16::from_be_bytes([bytes[index * 2], bytes[index * 2 + 1]]);
    }

    // Longest run of zero groups (first one wins a tie, as RFC 5952 requires).
    let (mut best_start, mut best_len) = (0usize, 0usize);
    let (mut run_start, mut run_len) = (0usize, 0usize);
    for (index, group) in groups.iter().enumerate() {
        if *group == 0 {
            if run_len == 0 {
                run_start = index;
            }
            run_len += 1;
            if run_len > best_len {
                best_start = run_start;
                best_len = run_len;
            }
        } else {
            run_len = 0;
        }
    }

    if best_len < 2 {
        return Some(
            groups
                .iter()
                .map(|group| format!("{group:x}"))
                .collect::<Vec<_>>()
                .join(":"),
        );
    }
    let head = groups[..best_start]
        .iter()
        .map(|group| format!("{group:x}"))
        .collect::<Vec<_>>()
        .join(":");
    let tail = groups[best_start + best_len..]
        .iter()
        .map(|group| format!("{group:x}"))
        .collect::<Vec<_>>()
        .join(":");
    Some(format!("{head}::{tail}"))
}

/// `0100007F:1F90` -> `127.0.0.1:8080`.
fn format_endpoint(hex: &str, v6: bool) -> Option<String> {
    let (address, port) = hex.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let address = if v6 {
        format_v6(address)?
    } else {
        format_v4(address)?
    };
    Some(if v6 {
        format!("[{address}]:{port}")
    } else {
        format!("{address}:{port}")
    })
}

/// Parse one table. A malformed row is skipped; the header line falls out on its own because its
/// second column is not an endpoint.
pub fn parse_table(text: &str, v6: bool, proto: &'static str) -> Vec<Socket> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // 0: sl, 1: local, 2: remote, 3: st, 4: tx:rx, 5: tr:when, 6: retrnsmt, 7: uid, 8: timeout,
        // 9: inode
        if fields.len() < 10 {
            continue;
        }
        let (Some(local), Some(remote)) = (
            format_endpoint(fields[1], v6),
            format_endpoint(fields[2], v6),
        ) else {
            continue;
        };
        out.push(Socket {
            proto,
            local,
            remote,
            state: fields[3].to_ascii_uppercase(),
            uid: fields[7].parse::<u32>().ok(),
            inode: fields[9].parse::<u64>().ok(),
        });
    }
    out
}

/// Both tables. `None` when neither exists, so the item is omitted instead of reported as 0.
pub fn read(fs: &Sysfs) -> Option<Vec<Socket>> {
    let mut sockets = Vec::new();
    let mut seen = false;
    for (path, v6, proto) in [(PROC_TCP, false, "tcp"), (PROC_TCP6, true, "tcp6")] {
        if let Ok(text) = fs.read_str(path) {
            seen = true;
            sockets.extend(parse_table(&text, v6, proto));
        }
    }
    seen.then_some(sockets)
}

/// `TCP_ESTABLISHED` rows across both families.
pub fn established(sockets: &[Socket]) -> u64 {
    sockets
        .iter()
        .filter(|socket| socket.state == STATE_ESTABLISHED)
        .count() as u64
}

pub fn established_count(fs: &Sysfs) -> Option<u64> {
    read(fs).map(|sockets| established(&sockets))
}

#[cfg(test)]
mod tests {
    use super::*;

    const V4: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 11111 1 0000000000000000 100 0 0 10 0\n\
   1: 0402A8C0:C350 0101A8C0:01BB 01 00000000:00000000 02:00000064 00000000  10123        0 22222 2 0000000000000000 20 4 30 10 -1\n\
   2: 0402A8C0:C351 0101A8C0:01BB 06 00000000:00000000 02:00000064 00000000  10123        0 0 2 0000000000000000 20 4 30 10 -1\n";

    #[test]
    fn parses_endpoints_uid_and_inode() {
        let sockets = parse_table(V4, false, "tcp");
        assert_eq!(sockets.len(), 3);
        assert_eq!(sockets[1].local, "192.168.2.4:50000");
        assert_eq!(sockets[1].remote, "192.168.1.1:443");
        assert_eq!(sockets[1].state, "01");
        assert_eq!(sockets[1].state_name(), "ESTABLISHED");
        assert_eq!(sockets[1].uid, Some(10_123));
        assert_eq!(sockets[1].inode, Some(22_222));
    }

    #[test]
    fn counts_only_established() {
        assert_eq!(established(&parse_table(V4, false, "tcp")), 1);
    }

    #[test]
    fn header_and_broken_rows_are_skipped() {
        let text = "  sl  local_address rem_address   st\n\
                    garbage\n\
                    0: zzzz 00000000:0000 01 0 0 0 0 0 0\n";
        assert!(parse_table(text, false, "tcp").is_empty());
    }

    #[test]
    fn ipv6_addresses_are_decompressed() {
        // ::1, and the v4-mapped 127.0.0.1, both exactly as the kernel prints them (each 32-bit
        // word in host byte order).
        assert_eq!(
            format_v6("00000000000000000000000001000000").as_deref(),
            Some("::1")
        );
        assert_eq!(
            format_v6("0000000000000000FFFF00000100007F").as_deref(),
            Some("::ffff:7f00:1")
        );
        // B80D0120 is 2001:db8 in host order.
        assert_eq!(
            format_v6("B80D0120000000000000000000000000").as_deref(),
            Some("2001:db8::")
        );
    }

    #[test]
    fn ipv6_without_a_long_zero_run_is_not_compressed() {
        // 102:304:506:708:90a:b0c:d0e:f10 has no zero group at all.
        assert_eq!(
            format_v6("04030201080706050C0B0A09100F0E0D").as_deref(),
            Some("102:304:506:708:90a:b0c:d0e:f10")
        );
        // A single zero group is not compressed to `::`: 2001:db8:0:1:2:3:4:5.
        assert_eq!(
            format_v6("B80D0120010000000300020005000400").as_deref(),
            Some("2001:db8:0:1:2:3:4:5")
        );
    }

    #[test]
    fn unknown_states_keep_their_code() {
        assert_eq!(state_name("0C"), "NEW_SYN_RECV");
        assert_eq!(state_name("FF"), "UNKNOWN");
    }
}
