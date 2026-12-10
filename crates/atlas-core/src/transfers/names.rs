//! File-name helpers: sanitising names for the temp area, the dangerous
//! extension list, and "keep both" naming.

/// Windows reserved device names (matched case-insensitively on the stem).
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Extensions of files that can run code (or silently trigger it) when
/// opened with the OS handler. Opening these requires explicit confirmation.
const DANGEROUS: &[&str] = &[
    "html",
    "htm",
    "svg",
    "xhtml",
    "mht",
    "docm",
    "xlsm",
    "pptm",
    "dotm",
    "xltm",
    "py",
    "pyw",
    "rb",
    "pl",
    "php",
    "msh",
    "swf",
    "jnlp",
    "chm",
    "vb",
    "wsc",
    "xll",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "scpt",
    "terminal",
    "dmg",
    "fileloc",
    "inetloc",
    "exe",
    "msi",
    "bat",
    "cmd",
    "com",
    "scr",
    "ps1",
    "ps1xml",
    "ps2",
    "psc1",
    "psc2",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "ws",
    "hta",
    "lnk",
    "reg",
    "jar",
    "dll",
    "cpl",
    "msc",
    "msp",
    "mst",
    "appx",
    "msix",
    "appxbundle",
    "msixbundle",
    "url",
    "scf",
    "pif",
    "gadget",
    "inf",
    "application",
    "sh",
    "bash",
    "command",
    "app",
    "desktop",
    "appimage",
    "run",
    "jnlp",
    "workflow",
    "action",
    "pkg",
    "deb",
    "rpm",
];

const MAX_NAME_BYTES: usize = 200;

/// Make `name` safe to use as a single local file name: removes path
/// separators and control characters, replaces characters that are invalid
/// on Windows, strips trailing dots/spaces, avoids reserved device names,
/// bounds the length, and falls back to `file`.
pub fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
        .map(|c| if "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let mut s = cleaned
        .trim_start_matches(' ')
        .trim_end_matches(['.', ' '])
        .to_string();
    if s.is_empty() {
        return "file".to_string();
    }
    let stem = s.split('.').next().unwrap_or("").trim_end_matches(' ');
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        s.insert(0, '_');
    }
    truncate_name(&s, MAX_NAME_BYTES)
}

fn truncate_name(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let (stem, ext) = match s.rfind('.') {
        Some(i) if i > 0 && s.len() - i <= 20 => (&s[..i], &s[i..]),
        _ => (s, ""),
    };
    let mut end = max.saturating_sub(ext.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = stem[..end].trim_end_matches(['.', ' ']);
    if stem.is_empty() {
        return "file".to_string();
    }
    format!("{stem}{ext}")
}

/// The lower-cased extension if `name` ends in a dangerous one.
pub fn dangerous_extension(name: &str) -> Option<String> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    DANGEROUS.contains(&ext.as_str()).then_some(ext)
}

/// `name (n).ext` for files, `name (n)` for directories and extensionless
/// names. A leading dot (".bashrc") is not treated as an extension.
pub fn keep_both_name(name: &str, is_dir: bool, n: u32) -> String {
    if !is_dir {
        if let Some(i) = name.rfind('.') {
            if i > 0 && i + 1 < name.len() {
                return format!("{} ({n}){}", &name[..i], &name[i..]);
            }
        }
    }
    format!("{name} ({n})")
}

/// Compact human-readable byte count for error messages.
pub fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dangerous_list_covers_active_content() {
        for ext in [
            "html", "htm", "svg", "xhtml", "mht", "docm", "xlsm", "pptm", "dotm", "xltm", "py",
            "pyw", "rb", "pl", "php", "msh", "swf", "jnlp",
        ] {
            assert_eq!(
                dangerous_extension(&format!("a.{}", ext.to_uppercase())).as_deref(),
                Some(ext)
            );
        }
        assert_eq!(dangerous_extension("a.txt"), None);
    }
}
