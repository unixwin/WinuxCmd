use std::path::Path;
use winux_core::{path::normalize_operand, test_support::MemCtx};

#[test]
fn child_read_rename_and_seek() {
    use std::io::{Read, Seek, SeekFrom};
    let m = MemCtx::new("child1900");
    m.write("fruit/in", "apple\npear\n");
    let c = m.ctx().with_cwd(m.path("fruit"));
    let src = c.cwd.join("in");
    let dst = c.cwd.join("out");
    let mut f = c.vfs.open_read(&src).unwrap();
    f.seek(SeekFrom::Start(6)).unwrap();
    let mut tail = String::new();
    f.read_to_string(&mut tail).unwrap();
    assert_eq!(tail, "pear\n");
    drop(f);
    c.vfs.rename(&src, &dst).unwrap();
    assert!(!m.exists("fruit/in"));
    assert_eq!(m.read("fruit/out").as_deref(), Some("apple\npear\n"));
    assert!(m.host_untouched());
}

#[test]
fn shell_leaf_precedence() {
    let mut m = MemCtx::new("leaf1900");
    m.env.set("WINUXSH_ROOT", r"Q:\orchard");
    let c = m.ctx();
    let bin = Path::new(r"Q:\orchard\usr\bin");
    c.vfs.create_dir_all(bin).unwrap();
    let read = || {
        let p = normalize_operand(c.env, c.vfs, &c.cwd, "/usr/bin/fruit");
        c.vfs.read(Path::new(&p)).unwrap()
    };
    c.vfs.write(&bin.join("fruit.exe"), b"pear").unwrap();
    assert_eq!(read(), b"pear");
    c.vfs.write(&bin.join("fruit"), b"apple").unwrap();
    assert_eq!(read(), b"apple");
}

#[test]
fn tmpdir_posix_and_native_agree() {
    for spelling in [r"Q:\fruit1900", "/Q/fruit1900"] {
        let mut m = MemCtx::new("tmp1900");
        m.env.set("WINUXSH_ROOT", r"Q:\orchard");
        m.env.set("TEMP", r"Q:\secondary1900");
        let base = Path::new(r"Q:\fruit1900");
        m.ctx().vfs.create_dir_all(base).unwrap();
        m.ctx().vfs.write(&base.join("item"), b"pear").unwrap();
        m.env.set("TMPDIR", spelling);
        let c = m.ctx();
        let p = normalize_operand(c.env, c.vfs, &c.cwd, "/tmp/item");
        assert_eq!(p, r"Q:\fruit1900\item", "{spelling}");
        assert_eq!(c.vfs.read(Path::new(&p)).unwrap(), b"pear");
    }
}
