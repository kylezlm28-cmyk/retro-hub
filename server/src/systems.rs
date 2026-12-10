//! The data-driven system registry.
//!
//! Detection is by file extension and by folder contents, first match
//! wins. Adding a system later is a new entry here, not a scanner
//! rewrite. Xbox 360 comes first (`.iso` is claimed by it), so PS1 —
//! whose images are also `.iso`/`.bin` — is deliberately not listed
//! yet: telling a PS1 `.iso` from an Xbox 360 `.iso` needs per-system
//! library folders, which is a config decision for when PS1 lands.

/// How one system is recognized in the library tree.
pub struct SystemDef {
    pub id: &'static str,
    pub name: &'static str,
    /// Lowercase extensions without the dot (compared case-insensitively).
    pub extensions: &'static [&'static str],
    /// Exact file names; a folder containing any of them is one game.
    pub folder_files: &'static [&'static str],
    /// File-name prefixes followed by exactly four digits
    /// (Xbox 360 GOD packages: `data0000`, `data0001`, ...).
    pub folder_file_prefixes: &'static [&'static str],
}

const XBOX360: SystemDef = SystemDef {
    id: "xbox360",
    name: "Xbox 360",
    extensions: &["iso", "xex"],
    folder_files: &["default.xex"],
    folder_file_prefixes: &["data"],
};

const SNES: SystemDef = SystemDef {
    id: "snes",
    name: "Super Nintendo",
    extensions: &["sfc", "smc"],
    folder_files: &[],
    folder_file_prefixes: &[],
};

const GBA: SystemDef = SystemDef {
    id: "gba",
    name: "Game Boy Advance",
    extensions: &["gba"],
    folder_files: &[],
    folder_file_prefixes: &[],
};

pub const SYSTEMS: &[SystemDef] = &[XBOX360, SNES, GBA];

pub fn system_for_extension<'a>(systems: &'a [SystemDef], ext: &str) -> Option<&'a SystemDef> {
    systems
        .iter()
        .find(|s| s.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

pub fn system_for_folder<'a>(
    systems: &'a [SystemDef],
    file_names: &[String],
) -> Option<&'a SystemDef> {
    systems.iter().find(|s| {
        s.folder_files
            .iter()
            .any(|f| file_names.iter().any(|n| n == f))
            || s.folder_file_prefixes.iter().any(|p| {
                file_names.iter().any(|n| {
                    n.strip_prefix(p).is_some_and(|rest| {
                        rest.len() == 4 && rest.bytes().all(|b| b.is_ascii_digit())
                    })
                })
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_belongs_to_xbox360_first() {
        assert_eq!(system_for_extension(SYSTEMS, "iso").unwrap().id, "xbox360");
        assert_eq!(system_for_extension(SYSTEMS, "ISO").unwrap().id, "xbox360");
        assert_eq!(system_for_extension(SYSTEMS, "xex").unwrap().id, "xbox360");
    }

    #[test]
    fn other_systems_match_their_extensions() {
        assert_eq!(system_for_extension(SYSTEMS, "sfc").unwrap().id, "snes");
        assert_eq!(system_for_extension(SYSTEMS, "gba").unwrap().id, "gba");
        assert!(system_for_extension(SYSTEMS, "zip").is_none());
        assert!(system_for_extension(SYSTEMS, "txt").is_none());
    }

    #[test]
    fn god_folder_marker_is_prefix_plus_four_digits() {
        let names = vec!["data0000".to_string(), "data0001".to_string()];
        assert_eq!(system_for_folder(SYSTEMS, &names).unwrap().id, "xbox360");

        let not_god = vec!["datafile.txt".to_string(), "database".to_string()];
        assert!(system_for_folder(SYSTEMS, &not_god).is_none());
    }

    #[test]
    fn extracted_folder_marker_is_default_xex() {
        let names = vec!["default.xex".to_string()];
        assert_eq!(system_for_folder(SYSTEMS, &names).unwrap().id, "xbox360");
        assert!(system_for_folder(SYSTEMS, &["readme.txt".to_string()]).is_none());
    }
}
