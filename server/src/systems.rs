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
    /// Library folder names that gate this system (compared
    /// case-insensitively, at any depth): a file only matches this
    /// system when one of its ancestor folders has one of these
    /// names. Empty = matches by extension anywhere. PSP is gated
    /// on the `psp` folder so its `.iso` files never clash with
    /// Xbox 360 (issue #26).
    pub folder_names: &'static [&'static str],
}

const XBOX360: SystemDef = SystemDef {
    id: "xbox360",
    name: "Xbox 360",
    extensions: &["iso", "xex"],
    folder_files: &["default.xex"],
    folder_file_prefixes: &["data"],
    folder_names: &[],
};

const SNES: SystemDef = SystemDef {
    id: "snes",
    name: "Super Nintendo",
    extensions: &["sfc", "smc"],
    folder_files: &[],
    folder_file_prefixes: &[],
    folder_names: &[],
};

const GBA: SystemDef = SystemDef {
    id: "gba",
    name: "Game Boy Advance",
    extensions: &["gba"],
    folder_files: &[],
    folder_file_prefixes: &[],
    folder_names: &[],
};

const GB: SystemDef = SystemDef {
    id: "gb",
    name: "Game Boy",
    extensions: &["gb"],
    folder_files: &[],
    folder_file_prefixes: &[],
    folder_names: &[],
};

const GBC: SystemDef = SystemDef {
    id: "gbc",
    name: "Game Boy Color",
    extensions: &["gbc"],
    folder_files: &[],
    folder_file_prefixes: &[],
    folder_names: &[],
};

const NDS: SystemDef = SystemDef {
    id: "nds",
    name: "Nintendo DS",
    extensions: &["nds"],
    folder_files: &[],
    folder_file_prefixes: &[],
    folder_names: &[],
};

const PSP: SystemDef = SystemDef {
    id: "psp",
    name: "PlayStation Portable",
    extensions: &["iso", "cso", "pbp"],
    folder_files: &[],
    folder_file_prefixes: &[],
    // Folder-gated (issue #26): only inside a `psp` library folder,
    // so `.iso` stays Xbox 360 everywhere else and stray `.cso` /
    // `.pbp` files outside that folder are not claimed.
    folder_names: &["psp"],
};

pub const SYSTEMS: &[SystemDef] = &[XBOX360, SNES, GBA, GB, GBC, NDS, PSP];

/// First system claiming `ext` by extension alone. Folder-gated
/// systems (non-empty `folder_names`, e.g. PSP) are skipped: they
/// only match inside their folder (see `system_for_file`).
pub fn system_for_extension<'a>(systems: &'a [SystemDef], ext: &str) -> Option<&'a SystemDef> {
    systems.iter().find(|s| {
        s.folder_names.is_empty() && s.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
    })
}

/// System for one library file: a folder-gated system whose folder
/// name appears among the file's ancestor folders (any depth,
/// case-insensitive) and whose extensions contain `ext` wins over
/// the plain extension match — that is what keeps a `.iso` under
/// `psp/` a PSP game while one anywhere else stays Xbox 360
/// (issue #26). `ancestor_folders` are the file's folder names
/// relative to the library root (the file name itself excluded).
pub fn system_for_file<'a>(
    systems: &'a [SystemDef],
    ext: &str,
    ancestor_folders: &[String],
) -> Option<&'a SystemDef> {
    systems
        .iter()
        .find(|s| {
            !s.folder_names.is_empty()
                && s.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
                && s.folder_names
                    .iter()
                    .any(|f| ancestor_folders.iter().any(|a| a.eq_ignore_ascii_case(f)))
        })
        .or_else(|| system_for_extension(systems, ext))
}

pub fn system_for_folder<'a>(
    systems: &'a [SystemDef],
    file_names: &[String],
) -> Option<&'a SystemDef> {
    systems
        .iter()
        .find(|s| folder_marker_matches(s, file_names))
}

/// Whether any of `file_names` (direct children of one directory)
/// marks that directory as a game folder for `system`. Matching is
/// case-insensitive: real GOD packages ship `Data0000`, not `data0000`.
pub fn folder_marker_matches(system: &SystemDef, file_names: &[String]) -> bool {
    system
        .folder_files
        .iter()
        .any(|f| file_names.iter().any(|n| n.eq_ignore_ascii_case(f)))
        || system.folder_file_prefixes.iter().any(|p| {
            file_names.iter().any(|n| {
                // `get`, not indexing: a multibyte character straddling
                // byte p.len() must not panic on oddly named files.
                n.len() == p.len() + 4
                    && n.get(..p.len())
                        .is_some_and(|head| head.eq_ignore_ascii_case(p))
                    && n.get(p.len()..)
                        .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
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
        assert_eq!(system_for_extension(SYSTEMS, "gb").unwrap().id, "gb");
        assert_eq!(system_for_extension(SYSTEMS, "GBC").unwrap().id, "gbc");
        assert_eq!(system_for_extension(SYSTEMS, "nds").unwrap().id, "nds");
        assert_eq!(system_for_extension(SYSTEMS, "NDS").unwrap().id, "nds");
        assert!(system_for_extension(SYSTEMS, "zip").is_none());
        assert!(system_for_extension(SYSTEMS, "txt").is_none());
    }

    #[test]
    fn psp_is_folder_gated_so_iso_stays_xbox360_outside_the_psp_folder() {
        let in_psp = |folders: &[&str]| {
            system_for_file(
                SYSTEMS,
                "iso",
                &folders.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            )
            .unwrap()
            .id
        };
        // Inside a `psp` folder (any depth, any case): PSP wins.
        assert_eq!(in_psp(&["psp"]), "psp");
        assert_eq!(in_psp(&["PSP"]), "psp");
        assert_eq!(in_psp(&["games", "psp"]), "psp");
        // Everywhere else the first extension match still wins.
        assert_eq!(in_psp(&[]), "xbox360");
        assert_eq!(in_psp(&["xbox360"]), "xbox360");

        // The PSP-only extensions are folder-gated too: outside a
        // `psp` folder nothing claims them.
        let folders = |folders: &[&str]| folders.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            system_for_file(SYSTEMS, "cso", &folders(&["psp"]))
                .unwrap()
                .id,
            "psp"
        );
        assert_eq!(
            system_for_file(SYSTEMS, "pbp", &folders(&["psp"]))
                .unwrap()
                .id,
            "psp"
        );
        assert!(system_for_file(SYSTEMS, "cso", &folders(&[])).is_none());
        assert!(system_for_file(SYSTEMS, "pbp", &folders(&["roms"])).is_none());
        // Extension matching alone never hands out the gated system.
        assert!(system_for_extension(SYSTEMS, "cso").is_none());
        assert!(system_for_extension(SYSTEMS, "pbp").is_none());
        assert_eq!(system_for_extension(SYSTEMS, "iso").unwrap().id, "xbox360");
    }

    #[test]
    fn god_folder_marker_is_prefix_plus_four_digits() {
        let names = vec!["data0000".to_string(), "data0001".to_string()];
        assert_eq!(system_for_folder(SYSTEMS, &names).unwrap().id, "xbox360");

        let not_god = vec!["datafile.txt".to_string(), "database".to_string()];
        assert!(system_for_folder(SYSTEMS, &not_god).is_none());

        // Real GOD packages use Data0000 capitalization.
        let upper = vec!["Data0000".to_string()];
        assert_eq!(system_for_folder(SYSTEMS, &upper).unwrap().id, "xbox360");

        // Non-ASCII names must not panic the byte-slice matching.
        let non_ascii = vec!["datéabc".to_string(), "Pokémon".to_string()];
        assert!(system_for_folder(SYSTEMS, &non_ascii).is_none());
    }

    #[test]
    fn extracted_folder_marker_is_default_xex() {
        let names = vec!["default.xex".to_string()];
        assert_eq!(system_for_folder(SYSTEMS, &names).unwrap().id, "xbox360");
        assert!(system_for_folder(SYSTEMS, &["readme.txt".to_string()]).is_none());
    }
}
