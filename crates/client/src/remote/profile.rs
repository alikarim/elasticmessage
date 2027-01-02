use super::{Error, Result};
use em_protocol::{id_ok, name_ok, new_id, sha};
use hyper::header::HeaderValue;
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub struct Credential(hyper::body::Bytes);
struct OwnedBearer(Zeroizing<Vec<u8>>);
impl AsRef<[u8]> for OwnedBearer {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}
impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credential([redacted])")
    }
}
impl Credential {
    /// Read a single bounded line. Pipes must also end after that line.
    pub fn read(mut input: impl Read, terminal: bool) -> Result<Self> {
        let mut value = Zeroizing::new(vec![0; 4104]);
        value[..7].copy_from_slice(b"Bearer ");
        let mut n = 7;
        loop {
            if input
                .read(&mut value[n..n + 1])
                .map_err(|_| Error::Credential)?
                == 0
            {
                if terminal {
                    return Err(Error::Credential);
                }
                break;
            }
            if value[n] == b'\n' {
                if !terminal
                    && input
                        .read(&mut value[n..n + 1])
                        .map_err(|_| Error::Credential)?
                        != 0
                {
                    return Err(Error::Credential);
                }
                break;
            }
            if n == 4103 || !value[n].is_ascii_graphic() || value[n] == b',' {
                return Err(Error::Credential);
            }
            n += 1;
        }
        if n == 7 {
            return Err(Error::Credential);
        }
        value.truncate(n);
        Ok(Self(hyper::body::Bytes::from_owner(OwnedBearer(value))))
    }
    pub(super) fn header(&self) -> HeaderValue {
        let mut h =
            HeaderValue::from_maybe_shared(self.0.clone()).expect("validated graphic bytes");
        h.set_sensitive(true);
        h
    }
    pub(super) fn fingerprint(&self) -> String {
        sha(&self.0)
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Observer,
    History(String),
    Agent { name: String, host_slot: String },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub origin: String,
    pub room: String,
    pub incarnation: String,
    pub mode: Mode,
    pub allow_remote: bool,
    pub pin: Option<String>,
    pub ca: Vec<u8>,
}
impl Profile {
    pub(super) fn validate(&self) -> Result<()> {
        if !(1..=128).contains(&self.room.len())
            || !self
                .room
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            || !id_ok(&self.incarnation, "inc_")
            || self.ca.is_empty()
            || self.ca.len() > 65536
            || self
                .pin
                .as_ref()
                .is_some_and(|p| p.len() != 64 || !p.bytes().all(|b| b.is_ascii_hexdigit()))
            || matches!(&self.mode,Mode::Agent{name,host_slot} if !name_ok(name) || host_slot.is_empty() || host_slot.len()>128 || !host_slot.bytes().all(|b|b.is_ascii_alphanumeric() || b"_-".contains(&b)))
            || matches!(&self.mode,Mode::History(n) if !name_ok(n))
        {
            return Err(Error::Profile);
        }
        self.endpoint().map(drop)
    }
    pub(super) fn endpoint(&self) -> Result<(String, u16)> {
        let a = self.origin.strip_prefix("https://").ok_or(Error::Profile)?;
        let (h, p) = a.rsplit_once(':').ok_or(Error::Profile)?;
        let port = p.parse::<u16>().map_err(|_| Error::Profile)?;
        if port == 0 || port.to_string() != p || h.is_empty() || h.len() > 253 {
            return Err(Error::Profile);
        }
        let host = if let Some(ip) = h.strip_prefix('[').and_then(|i| i.strip_suffix(']')) {
            let v = ip
                .parse::<std::net::Ipv6Addr>()
                .map_err(|_| Error::Profile)?;
            if v.to_ipv4_mapped().is_some() || v.to_string() != ip {
                return Err(Error::Profile);
            }
            ip
        } else {
            if h.parse::<std::net::Ipv4Addr>().is_err()
                && (h.split('.').any(|part| {
                    part.is_empty()
                        || part.len() > 63
                        || part.starts_with('-')
                        || part.ends_with('-')
                        || !part
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                }) || h
                    .rsplit('.')
                    .next()
                    .is_none_or(|s| s.bytes().all(|b| b.is_ascii_digit()) || s.starts_with("0x")))
            {
                return Err(Error::Profile);
            }
            h
        };
        if !self.allow_remote
            && host != "localhost"
            && !host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        {
            return Err(Error::Profile);
        }
        Ok((host.to_owned(), port))
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u8,
    profile: Profile,
    binding: String,
}
fn binding(p: &Profile, c: &Credential) -> String {
    sha(&em_protocol::canonical(&serde_json::json!([
        1,
        p,
        c.fingerprint()
    ])))
}

// A concurrent fork can keep the open file description alive until exec,
// even with CLOEXEC. Explicitly release after the last protected operation.
pub(super) struct Exclusive(File);
impl Exclusive {
    pub(super) fn acquire(f: File) -> Result<Self> {
        f.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::Busy,
            std::fs::TryLockError::Error(_) => Error::Storage,
        })?;
        Ok(Self(f))
    }
}
impl std::ops::Deref for Exclusive {
    type Target = File;
    fn deref(&self) -> &File {
        &self.0
    }
}
impl Drop for Exclusive {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub struct Profiles(PathBuf);
impl Profiles {
    /// Use a dedicated directory directly under a trusted home, outside projects.
    pub fn open(home: &Path) -> Result<Self> {
        if !home.is_absolute() {
            return Err(Error::Profile);
        }
        let root = home.canonicalize()?.join(".em-remote");
        match fs::DirBuilder::new().mode(0o700).create(&root) {
            Ok(()) => File::open(home)?.sync_all()?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err(Error::Storage),
        }
        let m = fs::symlink_metadata(&root)?;
        if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
            return Err(Error::Storage);
        }
        Ok(Self(root))
    }
    fn path(&self, alias: &str) -> Result<PathBuf> {
        if !name_ok(alias) {
            return Err(Error::Profile);
        }
        Ok(self.0.join(format!("profile-{alias}.json")))
    }
    /// New binding only. Existing profiles and unresolved work cannot be replaced.
    pub(super) fn save(&self, alias: &str, p: Profile, c: &Credential) -> Result<()> {
        p.validate()?;
        let path = self.path(alias)?;
        // Serialize publishers. Rename a complete single-link inode.
        let dir = Exclusive::acquire(File::open(&self.0)?)?;
        match path.symlink_metadata() {
            Ok(_) => return Err(Error::Exists),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err(Error::Storage),
        }
        let saved = Saved {
            version: 1,
            binding: binding(&p, c),
            profile: p,
        };
        let data = serde_json::to_vec(&saved).map_err(|_| Error::Storage)?;
        let tmp = self.0.join(new_id("creating_"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| {
            file.write_all(&data)?;
            file.sync_all()?;
            super::cut("profile.before");
            fs::rename(&tmp, &path)?;
            super::cut("profile.after");
            dir.sync_all()?;
            Ok::<(), Error>(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    pub fn load(&self, alias: &str, c: &Credential) -> Result<Profile> {
        let f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.path(alias)?)?;
        check_file(&f)?;
        if f.metadata()?.len() > 300000 {
            return Err(Error::Profile);
        }
        let s: Saved = serde_json::from_reader(f.take(300001)).map_err(|_| Error::Profile)?;
        s.profile.validate()?;
        if s.version != 1 || binding(&s.profile, c) != s.binding {
            return Err(Error::Binding);
        }
        Ok(s.profile)
    }
    pub(super) fn database(&self, p: &Profile, c: &Credential) -> (PathBuf, String) {
        let id = binding(p, c);
        (self.0.join(format!("{id}.sqlite")), id)
    }
}
pub(super) fn check_file(f: &File) -> Result<()> {
    let m = f.metadata()?;
    if !m.is_file()
        || m.nlink() != 1
        || m.mode() & 0o077 != 0
        || m.uid() != unsafe { libc::geteuid() }
    {
        return Err(Error::Storage);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c05_redaction_and_input() {
        let c = Credential::read(&b"disposable-pipe-marker\n"[..], false).unwrap();
        assert_eq!(format!("{c:?}"), "Credential([redacted])");
        assert!(c.header().is_sensitive());
        assert!(Credential::read(b"partial".as_slice(), true).is_err());
        assert!(Credential::read(&[b'x'; 4096][..], false).is_ok());
        for bad in [
            b"" as &[u8],
            b"more\nlines",
            b"two words",
            b"x,",
            b"x\r",
            b"x\0",
            &[b'x'; 4097],
        ] {
            assert!(Credential::read(bad, false).is_err())
        }
    }
    fn sample() -> Profile {
        Profile {
            ca: vec![1],
            mode: Mode::Observer,
            room: "Lab".into(),
            origin: "https://localhost:443".into(),
            incarnation: "inc_000000000001".into(),
            allow_remote: false,
            pin: None,
        }
    }
    #[test]
    fn c02_publisher_exit() {
        let c = Credential::read(&b"marker"[..], false).unwrap();
        if let Some(home) = std::env::var_os("EM_PROFILE_TEST_HOME") {
            Profiles::open(Path::new(&home))
                .unwrap()
                .save("lab", sample(), &c)
                .unwrap();
            panic!("missing cut");
        }
        for at in ["profile.before", "profile.after"] {
            let home = std::env::temp_dir().join(new_id("publish-"));
            crate::private_dir(&home).unwrap();
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "remote::profile::tests::c02_publisher_exit"])
                .env("EM_CLIENT_TEST_CUT", at)
                .env("EM_PROFILE_TEST_HOME", &home)
                .output()
                .unwrap();
            assert_eq!(child.status.code(), Some(86));
            let profiles = Profiles::open(&home).unwrap();
            if at == "profile.before" {
                assert!(!profiles.path("lab").unwrap().exists());
                profiles.save("lab", sample(), &c).unwrap();
            }
            let saved = profiles.load("lab", &c).unwrap();
            assert_eq!(binding(&saved, &c), binding(&sample(), &c));
            fs::remove_dir_all(home).unwrap();
        }
    }
    #[test]
    fn c02_release_while_an_inherited_descriptor_is_open() {
        let dir = std::env::temp_dir().join(new_id("private-"));
        crate::private_dir(&dir).unwrap();
        let take = || Exclusive::acquire(File::open(&dir).unwrap());
        let first = take().unwrap();
        let inherited = first.try_clone().unwrap();
        assert!(matches!(take(), Err(Error::Busy)));
        drop(first);
        drop(take().unwrap());
        drop(inherited);
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn c02_private_profiles() {
        let home = std::env::temp_dir().join(new_id("profiles-"));
        crate::private_dir(&home).unwrap();
        let profiles = Profiles::open(&home).unwrap();
        let c = Credential::read(&b"marker"[..], false).unwrap();
        let mut p = sample();
        assert!(profiles.save("../test", p.clone(), &c).is_err());
        profiles.save("lab", p.clone(), &c).unwrap();
        assert_eq!(profiles.save("lab", p.clone(), &c), Err(Error::Exists));
        let path = profiles.path("lab").unwrap();
        let other = profiles.path("other").unwrap();
        std::os::unix::fs::symlink(&path, &other).unwrap();
        assert!(profiles.load("other", &c).is_err());
        fs::hard_link(&path, profiles.path("copy").unwrap()).unwrap();
        assert!(profiles.load("lab", &c).is_err());
        for h in [
            "http://localhost:443",
            "https://user@localhost:443",
            "https://localhost:443?bearer",
            "https://localhost:443/",
            "https://127.1:443",
            "https://192.0.2.1:443",
            "https://[::ffff:127.0.0.1]:443",
        ] {
            p.origin = h.into();
            assert!(p.validate().is_err(), "{h}")
        }
        fs::remove_dir_all(home).unwrap();
    }
}
