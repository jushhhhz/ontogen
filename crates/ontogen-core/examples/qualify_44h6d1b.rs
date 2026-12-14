//! Test-only Windows candidate. A separate lease coordinates participating writers.
#[cfg(not(all(windows, target_pointer_width = "64")))]
fn main() {
    panic!("Windows 64-bit only")
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn main() {
    windows::run().unwrap()
}

#[cfg(all(windows, target_pointer_width = "64"))]
mod windows {
    use sha2::{Digest, Sha256};
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read, Write},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
    };
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    fn pause(label: &str) -> Result<()> {
        println!("{label}");
        io::stdout().flush()?;
        let mut s = String::new();
        io::stdin().read_line(&mut s)?;
        if s.trim() != "go" {
            return Err("controller stopped".into());
        }
        Ok(())
    }
    fn hash(data: &[u8]) -> String {
        format!("{:x}", Sha256::digest(data))
    }
    fn directory(name: &str, access: u32) -> io::Result<File> {
        OpenOptions::new()
            .access_mode(access)
            .share_mode(3)
            .custom_flags(0x02000000)
            .open(name)
    }

    // FILE_RENAME_INFO, native 64-bit layout, ReplaceIfExists = FALSE.
    #[repr(C)]
    struct Rename {
        flags: u32,
        root: usize,
        length: u32,
        name: [u16; 1024],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileInformationByHandle(
            handle: *mut std::ffi::c_void,
            class: u32,
            buffer: *const Rename,
            size: u32,
        ) -> i32;
    }
    fn claim(dir: &File) -> io::Result<()> {
        let path = std::env::current_dir()?.join(r"project\recovery\.ontogen");
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        let mut info = Rename {
            flags: 0,
            root: 0,
            length: (wide.len() * 2) as u32,
            name: [0; 1024],
        };
        assert!(wide.len() < info.name.len());
        info.name[..wide.len()].copy_from_slice(&wide);
        // SAFETY: owned live directory handle, bounded UTF-16 buffer and matching C layout.
        let ok = unsafe {
            SetFileInformationByHandle(
                dir.as_raw_handle(),
                3,
                &info,
                std::mem::size_of::<Rename>() as u32,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn run() -> Result<()> {
        assert_eq!(fs::read_to_string(".disposable")?, "44H.6D.1A");
        let mut args = std::env::args().skip(1);
        let probe = args.next().unwrap();
        let key = args.next().unwrap();
        assert!(matches!(key.as_str(), "a" | "b"));
        let pin = args.next().unwrap();
        let _project = directory("project", 0x80000080)?;
        let _root = directory("project/recovery", 0x80000080)?;
        let _private = directory("private", 0x80000080)?;
        let lease_path = format!("private/{key}.lock");
        if probe == "F01" {
            pause("start")?;
        }
        let lease = match OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&lease_path)
        {
            Ok(f) => f,
            Err(e) if e.raw_os_error() == Some(32) => {
                println!("unavailable");
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        let mut src = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(format!("{key}.db"))?;
        let mut bytes = vec![];
        src.read_to_end(&mut bytes)?;
        assert_eq!(hash(&bytes), pin);
        let stage = format!("private/{key}");
        fs::create_dir(&stage)?;
        let dir = directory(&stage, 0x10080)?;
        let file = Path::new(&stage).join("registry.sqlite3");
        let mut w = File::create_new(&file)?;
        w.write_all(&bytes)?;
        w.sync_all()?;
        drop(w);
        if probe == "T02" {
            pause("precheck")?;
        }
        let mut sealed = OpenOptions::new().read(true).share_mode(1).open(&file)?;
        let mut actual = vec![];
        sealed.read_to_end(&mut actual)?;
        if hash(&actual) != pin {
            println!("changed");
            return Ok(());
        }
        pause("verified")?;
        drop(sealed);
        if probe == "F04" {
            drop(lease);
            pause("lost")?;
            println!("protection_lost");
            return Ok(());
        }
        if fs::read_dir(&stage)?.count() != 1 {
            println!("inventory");
            return Ok(());
        }
        pause("released")?;
        if let Err(e) = claim(&dir) {
            println!("refused {}", e.raw_os_error().unwrap_or(-1));
            return Ok(());
        }
        if probe == "F05" {
            pause("published")?;
        }
        let target = Path::new("project/recovery/.ontogen");
        if fs::read_dir(target)?.count() != 1
            || hash(&fs::read(target.join("registry.sqlite3"))?) != pin
        {
            println!("indeterminate");
        } else {
            println!("created");
        }
        drop(lease);
        Ok(())
    }
}
