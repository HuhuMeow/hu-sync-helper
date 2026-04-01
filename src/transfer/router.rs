use std::fmt;

#[derive(Debug, Clone)]
pub enum TransferMethod {
    Scp,
    Rsync,
    TarSsh,
}

impl fmt::Display for TransferMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransferMethod::Scp => write!(f, "scp"),
            TransferMethod::Rsync => write!(f, "rsync"),
            TransferMethod::TarSsh => write!(f, "tar | ssh"),
        }
    }
}

/// Determine the transfer method based on the number of items and platform.
pub fn pick_method(paths: &[String], is_single_file: bool) -> TransferMethod {
    if is_single_file && paths.len() == 1 {
        return TransferMethod::Scp;
    }

    // Check for rsync availability
    if which::which("rsync").is_ok() {
        TransferMethod::Rsync
    } else {
        TransferMethod::TarSsh
    }
}

/// Check if a list of local paths represents a single file (not a directory).
pub fn is_single_local_file(paths: &[String]) -> bool {
    if paths.len() != 1 {
        return false;
    }
    std::fs::metadata(&paths[0])
        .map(|m| m.is_file())
        .unwrap_or(false)
}
