//! Disposable 44H.6D.1A process, driven only by scripts/qualify_44h6d1a.py.
#[cfg(not(all(windows, target_pointer_width = "64")))]
fn main() {
    panic!("Windows x64 fixture only")
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn main() {
    windows::run().unwrap();
}

#[cfg(all(windows, target_pointer_width = "64"))]
mod windows {
    use rusqlite::{Connection, OpenFlags, backup::Backup};
    use sha2::{Digest, Sha256};
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read, Write},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
        time::Duration,
    };
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    fn barrier(label: &str) -> Result<()> {
        println!("{label}");
        io::stdout().flush()?;
        let mut reply = String::new();
        io::stdin().read_line(&mut reply)?;
        if reply.trim() != "go" {
            return Err("controller stopped".into());
        }
        Ok(())
    }

    fn hash(data: &[u8]) -> String {
        format!("{:x}", Sha256::digest(data))
    }

    fn normalize(probe: &str) -> Result<()> {
        let src = Connection::open_with_flags(
            "source/.ontogen/registry.sqlite3",
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        src.execute_batch("BEGIN DEFERRED")?;
        let count: i64 = src.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
        if probe == "W07" {
            barrier("snapshot")?;
        }
        let tmp = "private/working.db";
        File::create_new(tmp)?;
        let mut out = Connection::open(tmp)?;
        Backup::new(&src, &mut out)?.run_to_completion(32, Duration::from_millis(2), None)?;
        src.execute_batch("ROLLBACK")?;
        if probe == "W08" {
            barrier("unsealed")?;
        }
        let mode: String = out.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
        assert_eq!(mode, "delete");
        assert_eq!(
            out.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))?,
            "ok"
        );
        assert_eq!(
            out.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))?,
            count
        );
        out.close().map_err(|(_, e)| e)?;
        assert_eq!(fs::read_dir("private")?.count(), 1);
        let bytes = fs::read(tmp)?;
        assert_eq!(&bytes[18..20], &[1, 1]);
        let digest = hash(&bytes);
        let mut final_file = File::create_new("normalized.db")?;
        final_file.write_all(&bytes)?;
        final_file.sync_all()?;
        drop(final_file);
        println!("sealed {digest}");
        Ok(())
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
        let mut args = std::env::args().skip(1);
        let probe = args.next().unwrap();
        let key = args.next().unwrap();
        assert!(matches!(key.as_str(), "a" | "b"));
        assert_eq!(fs::read_to_string(".disposable")?, "44H.6D.1A");
        if probe.starts_with('W') {
            return normalize(&probe);
        }
        let _project = directory("project", 0x80000080)?;
        let _root = directory("project/recovery", 0x80000080)?;
        let _parent = directory("private", 0x80000080)?;
        let mut src = match OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(format!("{key}.db"))
        {
            Ok(handle) => handle,
            Err(e) if e.raw_os_error() == Some(32) => {
                println!("sharing_refused");
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        if matches!(probe.as_str(), "R01" | "R02") {
            barrier("capture")?
        }
        let mut bytes = vec![];
        src.read_to_end(&mut bytes)?;
        let pin = args.next().unwrap();
        assert_eq!(hash(&bytes), pin);
        let stage = format!("private/{key}");
        fs::create_dir(&stage)?;
        let dir = directory(&stage, 0x10080)?;
        let file = Path::new(&stage).join("registry.sqlite3");
        let mut writer = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)?;
        writer.write_all(&bytes)?;
        writer.sync_all()?;
        drop(writer);
        if probe == "R04" {
            barrier("precheck")?
        }
        let mut sealed = OpenOptions::new().read(true).share_mode(1).open(file)?;
        let mut actual = vec![];
        sealed.read_to_end(&mut actual)?;
        if hash(&actual) != pin {
            println!("changed");
            return Ok(());
        }
        drop(src);
        barrier("commit")?;
        drop(sealed);
        if probe == "R05-gap" {
            barrier("released")?;
        }
        if let Err(e) = claim(&dir) {
            println!("refused {}", e.raw_os_error().unwrap_or(-1));
            return Ok(());
        }
        if matches!(probe.as_str(), "R10" | "N06") {
            barrier("published")?;
        }
        if hash(&fs::read("project/recovery/.ontogen/registry.sqlite3")?) != pin {
            println!("indeterminate");
            return Ok(());
        }
        println!("created");
        Ok(())
    }
}
