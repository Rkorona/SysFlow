//! `/sys/class/backlight/*` discovery, shared by the display module.
//!
//! The screen-state watcher in `crate::screen` still carries its own private helpers: it caches the
//! chosen node between polls, while the display module always wants the current picture. The
//! selection policy is identical — **the node with the highest current brightness**, which is what
//! the old SoCFlow `bl_find` shell helper did — and Step 3 of `docs/display-module-plan.md` folds the
//! watcher onto this module so only one implementation remains.

use crate::sysfs::Sysfs;

/// Device path of the backlight class directory.
pub const BACKLIGHT_DIR: &str = "/sys/class/backlight";

/// One readable backlight node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlight {
    /// Directory name, e.g. `panel0-backlight`.
    pub name: String,
    /// Current value of `<node>/brightness`.
    pub raw: u64,
    /// `<node>/max_brightness`, when the kernel exposes it.
    pub max: Option<u64>,
}

impl Backlight {
    /// `<node>/brightness` as a device path (not resolved against a fake root).
    pub fn brightness_path(&self) -> String {
        format!("{BACKLIGHT_DIR}/{}/brightness", self.name)
    }

    /// Current brightness as a percentage.
    ///
    /// `None` when the node reports no usable `max_brightness` — either the file is missing or it is
    /// 0. The reference device has a second node (`panel`) that reports `max_brightness=0`; calling
    /// that "0 %" would be a lie, since the node is simply not scalable.
    pub fn pct(&self) -> Option<u8> {
        self.max
            .filter(|max| *max > 0)
            .map(|max| pct(self.raw, max))
    }
}

/// `raw / max` as a percentage.
///
/// Zero stays zero (the panel is off). Any other value is clamped to `1..=100`: a dim node must not
/// render as "off" in a slider, and rounding must not produce 0 for a lit panel.
pub fn pct(raw: u64, max: u64) -> u8 {
    if raw == 0 || max == 0 {
        return 0;
    }
    let scaled = (raw.saturating_mul(100) + max / 2) / max;
    scaled.clamp(1, 100) as u8
}

/// Every readable node, sorted by name. An unreadable `brightness` silently drops that node rather
/// than failing the whole scan: a stale AOD node is better ignored than fatal.
pub fn list(fs: &Sysfs) -> Vec<Backlight> {
    let Ok(entries) = fs.list_dir(BACKLIGHT_DIR) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|name| {
            let raw = fs
                .read_str(&format!("{BACKLIGHT_DIR}/{name}/brightness"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()?;
            let max = fs
                .read_str(&format!("{BACKLIGHT_DIR}/{name}/max_brightness"))
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok());
            Some(Backlight { name, raw, max })
        })
        .collect()
}

/// The node to treat as "the panel": the highest current brightness.
///
/// Ties keep the first node in name order, mirroring the watcher's strict "replace only when
/// brighter" comparison so the two never disagree about which node is the panel.
pub fn best(fs: &Sysfs) -> Option<Backlight> {
    list(fs).into_iter().fold(None, |best, node| match best {
        Some(current) if current.raw >= node.raw => Some(current),
        _ => Some(node),
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sysflow-backlight-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sys/class/backlight")).unwrap();
        dir
    }

    fn node(root: &Path, name: &str, raw: &str, max: Option<&str>) {
        let dir = root.join("sys/class/backlight").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("brightness"), format!("{raw}\n")).unwrap();
        if let Some(max) = max {
            std::fs::write(dir.join("max_brightness"), format!("{max}\n")).unwrap();
        }
    }

    #[test]
    fn no_nodes_is_empty() {
        let root = temp("empty");
        let fs = Sysfs::new(&root);
        assert!(list(&fs).is_empty());
        assert!(best(&fs).is_none());
    }

    #[test]
    fn list_reports_raw_and_max() {
        let root = temp("list");
        node(&root, "panel0", "812", Some("2047"));
        let fs = Sysfs::new(&root);
        let nodes = list(&fs);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name, "panel0");
        assert_eq!(nodes[0].raw, 812);
        assert_eq!(nodes[0].max, Some(2047));
        assert_eq!(
            nodes[0].brightness_path(),
            "/sys/class/backlight/panel0/brightness"
        );
    }

    #[test]
    fn unreadable_nodes_are_skipped_not_fatal() {
        let root = temp("garbage");
        node(&root, "good", "100", Some("255"));
        let bad = root.join("sys/class/backlight/bad");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("brightness"), "not-a-number\n").unwrap();
        let fs = Sysfs::new(&root);
        let nodes = list(&fs);
        assert_eq!(nodes.len(), 1, "the malformed node must be dropped");
        assert_eq!(nodes[0].name, "good");
    }

    #[test]
    fn best_picks_the_brightest_node() {
        let root = temp("best");
        node(&root, "a-aod", "12", Some("2047"));
        node(&root, "b-panel", "1600", Some("2047"));
        let fs = Sysfs::new(&root);
        let chosen = best(&fs).unwrap();
        assert_eq!(chosen.name, "b-panel");
        assert_eq!(chosen.raw, 1600);
    }

    #[test]
    fn a_tie_keeps_the_first_name() {
        let root = temp("tie");
        node(&root, "a", "900", Some("2047"));
        node(&root, "b", "900", Some("2047"));
        let fs = Sysfs::new(&root);
        assert_eq!(best(&fs).unwrap().name, "a");
    }

    #[test]
    fn pct_edges_are_clamped() {
        assert_eq!(pct(0, 2047), 0);
        assert_eq!(pct(1, 2047), 1, "a lit panel is never 0 %");
        assert_eq!(pct(2047, 2047), 100);
        assert_eq!(pct(1024, 2047), 50);
        assert_eq!(pct(10, 0), 0, "a zero maximum cannot be scaled");
        assert_eq!(pct(4000, 2047), 100, "above maximum clamps to 100");
    }

    #[test]
    fn pct_is_absent_without_a_usable_max_brightness() {
        let root = temp("nomax");
        node(&root, "panel0", "800", None);
        // The reference device also ships a node that reports max_brightness=0.
        node(&root, "panel", "0", Some("0"));
        let fs = Sysfs::new(&root);
        let nodes = list(&fs);
        let panel0 = nodes.iter().find(|node| node.name == "panel0").unwrap();
        assert_eq!(panel0.max, None);
        assert_eq!(panel0.pct(), None);
        let panel = nodes.iter().find(|node| node.name == "panel").unwrap();
        assert_eq!(panel.max, Some(0));
        assert_eq!(panel.pct(), None, "a zero maximum is not a percentage");
    }
}
