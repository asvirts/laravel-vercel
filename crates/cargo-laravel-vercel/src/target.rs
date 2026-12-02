//! Target triple helpers.

/// The default compilation target: Vercel Functions run on x86_64 Amazon
/// Linux 2023 (glibc 2.34).
pub const DEFAULT_TARGET: &str = "x86_64-unknown-linux-gnu";

/// Strip a `cargo zigbuild` glibc suffix (`x86_64-unknown-linux-gnu.2.34`
/// becomes `x86_64-unknown-linux-gnu`). Cargo writes artifacts under the
/// directory named by the bare triple.
pub fn base_triple(target: &str) -> &str {
    match target.split_once('.') {
        Some((triple, suffix))
            if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit() || c == '.') =>
        {
            triple
        }
        _ => target,
    }
}

/// The Vercel `architecture` value for a target triple, if Vercel supports
/// it.
pub fn vercel_architecture(target: &str) -> Option<&'static str> {
    match base_triple(target).split('-').next()? {
        "x86_64" => Some("x86_64"),
        "aarch64" => Some("arm64"),
        _ => None,
    }
}

/// Whether binaries for `target` can run on Vercel (Linux, glibc or musl).
pub fn is_vercel_compatible(target: &str) -> bool {
    let triple = base_triple(target);
    vercel_architecture(triple).is_some()
        && (triple.ends_with("-linux-gnu") || triple.ends_with("-linux-musl"))
}

/// Whether the machine running the build is a Linux host, where Linux targets
/// can usually be linked without extra tooling.
pub fn host_is_linux() -> bool {
    cfg!(target_os = "linux")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_glibc_suffix() {
        assert_eq!(
            base_triple("x86_64-unknown-linux-gnu.2.34"),
            "x86_64-unknown-linux-gnu"
        );
        assert_eq!(
            base_triple("x86_64-unknown-linux-gnu"),
            "x86_64-unknown-linux-gnu"
        );
        assert_eq!(
            base_triple("thumbv7em-none-eabihf"),
            "thumbv7em-none-eabihf"
        );
    }

    #[test]
    fn maps_architectures() {
        assert_eq!(vercel_architecture(DEFAULT_TARGET), Some("x86_64"));
        assert_eq!(
            vercel_architecture("aarch64-unknown-linux-gnu.2.34"),
            Some("arm64")
        );
        assert_eq!(vercel_architecture("i686-unknown-linux-gnu"), None);
    }

    #[test]
    fn detects_compatible_targets() {
        assert!(is_vercel_compatible(DEFAULT_TARGET));
        assert!(is_vercel_compatible("aarch64-unknown-linux-musl"));
        assert!(!is_vercel_compatible("aarch64-apple-darwin"));
        assert!(!is_vercel_compatible("x86_64-pc-windows-msvc"));
    }
}
