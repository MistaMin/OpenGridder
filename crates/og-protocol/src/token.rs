//! Shared secret in the handshake (bytes 56..64). AudioGridder never sent one,
//! so this port rejects any client that does not know the server's token.
//!
//! The server creates the token file once. A client on the same Mac reads the
//! same file. A client on another Mac copies the file, or sets `OG_TOKEN`.

#[cfg(unix)]
use std::io::Read;
use std::io::Write;
use std::path::PathBuf;

/// macOS: `~/Library/Application Support/OpenGridder/token`. Windows:
/// `%APPDATA%\OpenGridder\token`. Linux: `$XDG_CONFIG_HOME` (or `~/.config`)`/OpenGridder/token`.
fn path() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else if cfg!(windows) {
        var("APPDATA")?
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(base.join("OpenGridder/token"))
}

fn parse(text: &str) -> Option<u64> {
    u64::from_str_radix(text.trim(), 16).ok().filter(|token| *token != 0)
}

/// The token a client sends: `OG_TOKEN`, else the token file, else 0 (always refused).
pub fn load() -> u64 {
    if let Some(token) = std::env::var("OG_TOKEN").ok().as_deref().and_then(parse) {
        return token;
    }
    path().and_then(|p| std::fs::read_to_string(p).ok()).as_deref().and_then(parse).unwrap_or(0)
}

/// The token the server requires. Creates a random one (file mode 0600) on first run.
pub fn load_or_create() -> std::io::Result<u64> {
    let token = load();
    if token != 0 {
        return Ok(token);
    }
    let file = path().ok_or_else(|| std::io::Error::other("HOME is not set"))?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let token = random()? | 1;
    // Write a private file first, then link it into place: the link fails if another server got
    // there first, and nobody ever reads a half-written token.
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Windows keeps the file private through the user profile's own permissions.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&temp)?;
    writeln!(out, "{token:016x}")?;
    drop(out);
    let linked = std::fs::hard_link(&temp, &file);
    if linked.is_err() && load() == 0 {
        // The file is there but holds no token (damaged): replace it.
        std::fs::rename(&temp, &file)?;
        return Ok(token);
    }
    let _ = std::fs::remove_file(&temp);
    match load() {
        0 => Err(std::io::Error::other("the token file could not be written")),
        token => Ok(token),
    }
}

#[cfg(unix)]
fn random() -> std::io::Result<u64> {
    let mut bytes = [0u8; 8];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// The Windows system generator.
#[cfg(windows)]
fn random() -> std::io::Result<u64> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: *mut core::ffi::c_void, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }
    const SYSTEM_PREFERRED: u32 = 2;
    let mut bytes = [0u8; 8];
    // SAFETY: the buffer is 8 bytes long and the length says so.
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), 8, SYSTEM_PREFERRED) };
    if status < 0 {
        return Err(std::io::Error::other("BCryptGenRandom failed"));
    }
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn zero_and_junk_are_not_tokens() {
        assert_eq!(parse("00000000000000ff\n"), Some(255));
        assert_eq!(parse("0"), None);
        assert_eq!(parse("not hex"), None);
    }
}
