use crate::procfs::MapEntry;
use goblin::elf::header::{ET_DYN, ET_EXEC};
use goblin::elf::program_header::{PF_W, PF_X, PT_LOAD};
use goblin::elf::section_header::SHT_NOBITS;
use goblin::Object;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExecutableLayout {
    pub code_start: u64,
    pub code_end: u64,
    pub data_start: u64,
    pub data_end: u64,
    pub bss_start: u64,
    pub bss_end: u64,
    pub elf_base: u64,
    pub bss_present: bool,
}

#[derive(Debug, Clone, Copy)]
struct LoadSegment {
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    flags: u32,
}

#[derive(Debug, Clone, Default)]
struct ExecutableDescription {
    elf_type: u16,
    loads: Vec<LoadSegment>,
    text: Option<(u64, u64)>,
    data: Option<(u64, u64)>,
    bss: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExecutableIdentity {
    device: u64,
    inode: u64,
    size: u64,
    mtime_seconds: i64,
    mtime_nanoseconds: i64,
}

impl ExecutableIdentity {
    fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            mtime_seconds: metadata.mtime(),
            mtime_nanoseconds: metadata.mtime_nsec(),
        }
    }
}

#[derive(Debug, Default)]
pub struct ExecutableCache {
    identity: Option<ExecutableIdentity>,
    exe_path: Option<String>,
    description: Option<ExecutableDescription>,
    read_count: usize,
    parse_count: usize,
}

impl ExecutableCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.identity = None;
        self.exe_path = None;
        self.description = None;
    }

    #[cfg(test)]
    pub(crate) fn read_count(&self) -> usize {
        self.read_count
    }

    #[cfg(test)]
    pub(crate) fn parse_count(&self) -> usize {
        self.parse_count
    }

    #[cfg(test)]
    pub(crate) fn is_cached(&self) -> bool {
        self.identity.is_some()
    }

    pub fn layout(&mut self, exe_link: &Path, maps: &[MapEntry]) -> Option<ExecutableLayout> {
        let metadata = match std::fs::metadata(exe_link) {
            Ok(metadata) => metadata,
            Err(_) => {
                self.clear();
                return None;
            }
        };
        let identity = ExecutableIdentity::from_metadata(&metadata);
        let exe_path = std::fs::read_link(exe_link)
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_else(|_| exe_link.to_string_lossy().to_string());
        let refresh =
            self.identity != Some(identity) || self.exe_path.as_deref() != Some(exe_path.as_str());
        if refresh {
            self.clear();
            let bytes = match std::fs::read(exe_link) {
                Ok(bytes) => bytes,
                Err(_) => return None,
            };
            self.read_count = self.read_count.saturating_add(1);
            self.parse_count = self.parse_count.saturating_add(1);
            self.identity = Some(identity);
            self.exe_path = Some(exe_path.clone());
            self.description = parse_description(&bytes);
        }
        self.description.as_ref()?.layout(maps, &exe_path)
    }
}

fn page_start(value: u64) -> u64 {
    static PAGE_SIZE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let page_size = *PAGE_SIZE.get_or_init(|| {
        let configured = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if configured > 0 {
            configured as u64
        } else {
            4096
        }
    });
    value / page_size * page_size
}

fn normalize_path(value: &str) -> &str {
    value.strip_suffix(" (deleted)").unwrap_or(value)
}

fn escape_maps_path(value: &str) -> String {
    value.replace('\n', "\\012")
}

#[cfg(test)]
fn path_matches(map_path: &str, exe_path: &str) -> bool {
    let map_path = normalize_path(map_path);
    let exe_path = normalize_path(exe_path);
    map_path == exe_path || map_path == normalize_path(&escape_maps_path(exe_path))
}

fn escaped_path_matches(map_path: &str, exe_path: &str, escaped_exe_path: &str) -> bool {
    let map_path = normalize_path(map_path);
    map_path == exe_path || map_path == escaped_exe_path
}

fn load_bias(loads: &[LoadSegment], maps: &[MapEntry], exe_path: &str) -> Option<u64> {
    let exe_path = normalize_path(exe_path);
    let escaped_exe_path = escape_maps_path(exe_path);
    let escaped_exe_path = normalize_path(&escaped_exe_path);
    for load in loads {
        let offset = page_start(load.offset);
        if let Some(map) = maps.iter().find(|entry| {
            entry.offset == offset
                && escaped_path_matches(&entry.pathname, exe_path, escaped_exe_path)
        }) {
            return Some(map.start.saturating_sub(page_start(load.vaddr)));
        }
    }
    None
}

fn named_section_range(elf: &goblin::elf::Elf, name: &str) -> Option<(u64, u64)> {
    elf.section_headers
        .iter()
        .find(|section| {
            section.sh_size > 0 && elf.shdr_strtab.get_at(section.sh_name) == Some(name)
        })
        .map(|section| (section.sh_addr, section.sh_addr.saturating_add(section.sh_size)))
}

fn parse_description(bytes: &[u8]) -> Option<ExecutableDescription> {
    let elf = match Object::parse(bytes) {
        Ok(Object::Elf(elf)) => elf,
        _ => return None,
    };
    let loads = elf
        .program_headers
        .iter()
        .filter(|header| header.p_type == PT_LOAD)
        .map(|header| LoadSegment {
            offset: header.p_offset,
            vaddr: header.p_vaddr,
            filesz: header.p_filesz,
            memsz: header.p_memsz,
            flags: header.p_flags,
        })
        .collect();
    let bss = elf
        .section_headers
        .iter()
        .find(|section| {
            section.sh_type == SHT_NOBITS && elf.shdr_strtab.get_at(section.sh_name) == Some(".bss")
        })
        .map(|section| (section.sh_addr, section.sh_addr.saturating_add(section.sh_size)));
    Some(ExecutableDescription {
        elf_type: elf.header.e_type,
        loads,
        text: named_section_range(&elf, ".text"),
        data: named_section_range(&elf, ".data"),
        bss,
    })
}

#[cfg(feature = "fuzzing")]
pub(crate) fn fuzz_parse_description(bytes: &[u8]) {
    let _ = parse_description(bytes);
}

impl ExecutableDescription {
    fn layout(&self, maps: &[MapEntry], exe_path: &str) -> Option<ExecutableLayout> {
        let bias = if self.elf_type == ET_EXEC {
            0
        } else if self.elf_type == ET_DYN {
            load_bias(&self.loads, maps, exe_path)?
        } else {
            return None;
        };
        let mut layout = ExecutableLayout::default();
        let mut first_load_vaddr = u64::MAX;
        let mut code_start = u64::MAX;
        let mut code_end = 0u64;
        let mut data_start = u64::MAX;
        let mut data_end = 0u64;

        for load in &self.loads {
            first_load_vaddr = first_load_vaddr.min(page_start(load.vaddr));
            let start = bias.saturating_add(load.vaddr);
            if load.flags & PF_X != 0 {
                code_start = code_start.min(start);
                code_end = code_end.max(start.saturating_add(load.memsz.max(load.filesz)));
            }
            if load.flags & PF_W != 0 {
                data_start = data_start.min(start);
                data_end = data_end.max(start.saturating_add(load.filesz));
            }
        }

        if let Some((start, end)) = self.text {
            layout.code_start = bias.saturating_add(start);
            layout.code_end = bias.saturating_add(end);
        } else if code_start != u64::MAX {
            layout.code_start = code_start;
            layout.code_end = code_end;
        }
        if let Some((start, end)) = self.data {
            layout.data_start = bias.saturating_add(start);
            layout.data_end = bias.saturating_add(end);
        } else if data_start != u64::MAX {
            layout.data_start = data_start;
            layout.data_end = data_end;
        }
        if first_load_vaddr != u64::MAX {
            layout.elf_base = bias.saturating_add(first_load_vaddr);
        }
        if let Some((start, end)) = self.bss {
            layout.bss_start = bias.saturating_add(start);
            layout.bss_end = bias.saturating_add(end);
            layout.bss_present = true;
        }
        Some(layout)
    }
}

pub fn executable_layout(exe_link: &Path, maps: &[MapEntry]) -> Option<ExecutableLayout> {
    ExecutableCache::new().layout(exe_link, maps)
}

pub fn exact_bss_range(exe_link: &Path, maps: &[MapEntry]) -> Option<(u64, u64)> {
    let layout = executable_layout(exe_link, maps)?;
    if !layout.bss_present {
        return None;
    }
    Some((layout.bss_start, layout.bss_end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn put_u16(buf: &mut [u8], offset: usize, value: u16) {
        buf[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(buf: &mut [u8], offset: usize, value: u32) {
        buf[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(buf: &mut [u8], offset: usize, value: u64) {
        buf[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn elf_fixture(elf_type: u16, bss_addr: u64, bss_size: u64) -> Vec<u8> {
        elf_fixture_with_data(elf_type, bss_addr, bss_size, false)
    }

    fn elf_fixture_with_data(
        elf_type: u16,
        bss_addr: u64,
        bss_size: u64,
        with_data: bool,
    ) -> Vec<u8> {
        let phnum = if with_data { 2usize } else { 1usize };
        let shoff = 64 + phnum * 56;
        let data_offset = shoff + 3 * 64;
        let shstr = b"\0.bss\0.shstrtab\0";
        let mut buf = vec![0u8; data_offset + shstr.len()];
        buf[0..4].copy_from_slice(b"\x7fELF");
        buf[4] = 2;
        buf[5] = 1;
        buf[6] = 1;
        put_u16(&mut buf, 16, elf_type);
        put_u16(&mut buf, 18, 62);
        put_u32(&mut buf, 20, 1);
        put_u64(&mut buf, 32, if phnum > 0 { 64 } else { 0 });
        put_u64(&mut buf, 40, shoff as u64);
        put_u16(&mut buf, 52, 64);
        put_u16(&mut buf, 54, 56);
        put_u16(&mut buf, 56, phnum as u16);
        put_u16(&mut buf, 58, 64);
        put_u16(&mut buf, 60, 3);
        put_u16(&mut buf, 62, 2);

        let ph = 64;
        put_u32(&mut buf, ph, PT_LOAD);
        put_u32(&mut buf, ph + 4, 5);
        put_u64(&mut buf, ph + 8, 0);
        put_u64(&mut buf, ph + 16, 0);
        put_u64(&mut buf, ph + 24, 0);
        put_u64(&mut buf, ph + 32, 0x1000);
        put_u64(&mut buf, ph + 40, 0x2000);
        put_u64(&mut buf, ph + 48, 0x1000);

        if with_data {
            let data = ph + 56;
            put_u32(&mut buf, data, PT_LOAD);
            put_u32(&mut buf, data + 4, 6);
            put_u64(&mut buf, data + 8, 0x2000);
            put_u64(&mut buf, data + 16, 0x4000);
            put_u64(&mut buf, data + 24, 0x4000);
            put_u64(&mut buf, data + 32, 0x1000);
            put_u64(&mut buf, data + 40, 0x2000);
            put_u64(&mut buf, data + 48, 0x1000);
        }

        let bss = shoff + 64;
        put_u32(&mut buf, bss, 1);
        put_u32(&mut buf, bss + 4, SHT_NOBITS);
        put_u64(&mut buf, bss + 8, 3);
        put_u64(&mut buf, bss + 16, bss_addr);
        put_u64(&mut buf, bss + 24, 0);
        put_u64(&mut buf, bss + 32, bss_size);
        put_u64(&mut buf, bss + 48, 32);

        let strtab = shoff + 128;
        put_u32(&mut buf, strtab, 6);
        put_u32(&mut buf, strtab + 4, 3);
        put_u64(&mut buf, strtab + 24, data_offset as u64);
        put_u64(&mut buf, strtab + 32, shstr.len() as u64);
        buf[data_offset..].copy_from_slice(shstr);
        buf
    }

    #[test]
    fn derives_code_data_and_load_bias_from_program_headers() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("fixture");
        fs::write(&exe, elf_fixture_with_data(ET_EXEC, 0x6000, 0x100, true)).unwrap();
        let layout = executable_layout(&exe, &[]).unwrap();
        assert_eq!((layout.code_start, layout.code_end), (0, 0x2000));
        assert_eq!((layout.data_start, layout.data_end), (0x4000, 0x5000));
        assert_eq!((layout.bss_start, layout.bss_end), (0x6000, 0x6100));
        assert_eq!(layout.elf_base, 0);

        fs::write(&exe, elf_fixture_with_data(ET_DYN, 0x5000, 0x100, true)).unwrap();
        let maps = vec![MapEntry {
            start: 0x500000,
            end: 0x501000,
            perms: "r-xp".to_string(),
            offset: 0,
            device: "00:00".to_string(),
            inode: 1,
            pathname: exe.to_string_lossy().to_string(),
        }];
        let layout = executable_layout(&exe, &maps).unwrap();
        assert_eq!((layout.code_start, layout.code_end), (0x500000, 0x502000));
        assert_eq!((layout.data_start, layout.data_end), (0x504000, 0x505000));
        assert_eq!((layout.bss_start, layout.bss_end), (0x505000, 0x505100));
        assert_eq!(layout.elf_base, 0x500000);
    }

    #[test]
    fn reads_exact_bss_for_exec_and_pie() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("fixture");
        fs::write(&exe, elf_fixture(ET_EXEC, 0x600000, 0x1234)).unwrap();
        assert_eq!(exact_bss_range(&exe, &[]), Some((0x600000, 0x601234)));

        fs::write(&exe, elf_fixture(ET_DYN, 0x4000, 0x100)).unwrap();
        let maps = vec![MapEntry {
            start: 0x500000,
            end: 0x501000,
            perms: "r--p".to_string(),
            offset: 0,
            device: "00:00".to_string(),
            inode: 1,
            pathname: exe.to_string_lossy().to_string(),
        }];
        assert_eq!(exact_bss_range(&exe, &maps), Some((0x504000, 0x504100)));
    }

    fn map_at(path: &Path, start: u64) -> MapEntry {
        MapEntry {
            start,
            end: start + 0x1000,
            perms: "r-xp".to_string(),
            offset: 0,
            device: "00:00".to_string(),
            inode: 1,
            pathname: path.to_string_lossy().to_string(),
        }
    }

    #[test]
    fn static_description_is_cached_while_load_bias_is_recomputed() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("fixture");
        fs::write(&exe, elf_fixture_with_data(ET_DYN, 0x5000, 0x100, true)).unwrap();
        let mut cache = ExecutableCache::new();

        let first = cache.layout(&exe, &[map_at(&exe, 0x500000)]).unwrap();
        assert_eq!((first.code_start, first.data_start), (0x500000, 0x504000));
        assert_eq!((cache.read_count(), cache.parse_count()), (1, 1));

        let relocated = cache.layout(&exe, &[map_at(&exe, 0x700000)]).unwrap();
        assert_eq!((relocated.code_start, relocated.data_start), (0x700000, 0x704000));
        assert_eq!((cache.read_count(), cache.parse_count()), (1, 1));
    }

    #[test]
    fn executable_identity_change_invalidates_cached_description() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("fixture");
        let replacement = dir.path().join("replacement");
        fs::write(&exe, elf_fixture_with_data(ET_DYN, 0x5000, 0x100, true)).unwrap();
        fs::write(&replacement, elf_fixture(ET_EXEC, 0x6000, 0x200)).unwrap();
        let mut cache = ExecutableCache::new();

        assert!(cache.layout(&exe, &[map_at(&exe, 0x500000)]).is_some());
        fs::rename(&replacement, &exe).unwrap();
        let layout = cache.layout(&exe, &[]).unwrap();
        assert_eq!((layout.code_start, layout.bss_start), (0, 0x6000));
        assert_eq!((cache.read_count(), cache.parse_count()), (2, 2));

        fs::remove_file(&exe).unwrap();
        assert!(cache.layout(&exe, &[]).is_none());
        assert_eq!((cache.read_count(), cache.parse_count()), (2, 2));
    }

    fn multi_load_elf_fixture(elf_type: u16, with_sections: bool) -> Vec<u8> {
        let phnum = 3usize;
        let shnum = if with_sections { 5usize } else { 3usize };
        let shoff = 64 + phnum * 56;
        let shstr: &[u8] = if with_sections {
            b"\0.text\0.data\0.bss\0.shstrtab\0"
        } else {
            b"\0.bss\0.shstrtab\0"
        };
        let shstr_offset = shoff + shnum * 64;
        let mut buf = vec![0u8; shstr_offset + shstr.len()];
        buf[0..4].copy_from_slice(b"\x7fELF");
        buf[4] = 2;
        buf[5] = 1;
        buf[6] = 1;
        put_u16(&mut buf, 16, elf_type);
        put_u16(&mut buf, 18, 62);
        put_u32(&mut buf, 20, 1);
        put_u64(&mut buf, 32, 64);
        put_u64(&mut buf, 40, shoff as u64);
        put_u16(&mut buf, 52, 64);
        put_u16(&mut buf, 54, 56);
        put_u16(&mut buf, 56, phnum as u16);
        put_u16(&mut buf, 58, 64);
        put_u16(&mut buf, 60, shnum as u16);
        put_u16(&mut buf, 62, (shnum - 1) as u16);

        let write_load = |buf: &mut [u8],
                          offset: usize,
                          flags: u32,
                          file_offset: u64,
                          vaddr: u64,
                          filesz: u64,
                          memsz: u64| {
            put_u32(buf, offset, PT_LOAD);
            put_u32(buf, offset + 4, flags);
            put_u64(buf, offset + 8, file_offset);
            put_u64(buf, offset + 16, vaddr);
            put_u64(buf, offset + 24, vaddr);
            put_u64(buf, offset + 32, filesz);
            put_u64(buf, offset + 40, memsz);
            put_u64(buf, offset + 48, 0x1000);
        };
        write_load(&mut buf, 64, 5, 0, 0x1000, 0x400, 0x400);
        write_load(&mut buf, 64 + 56, 6, 0x2000, 0x3000, 0x100, 0x100);
        write_load(&mut buf, 64 + 112, 6, 0x3000, 0x6000, 0x200, 0x300);

        let write_section = |buf: &mut [u8],
                             offset: usize,
                             name: u32,
                             kind: u32,
                             flags: u64,
                             addr: u64,
                             file_offset: u64,
                             size: u64| {
            put_u32(buf, offset, name);
            put_u32(buf, offset + 4, kind);
            put_u64(buf, offset + 8, flags);
            put_u64(buf, offset + 16, addr);
            put_u64(buf, offset + 24, file_offset);
            put_u64(buf, offset + 32, size);
        };

        if with_sections {
            write_section(&mut buf, shoff + 64, 1, 1, 0x6, 0x1000, 0x1000, 0x400);
            write_section(&mut buf, shoff + 128, 7, 1, 0x3, 0x6000, 0x3000, 0x180);
            write_section(&mut buf, shoff + 192, 13, SHT_NOBITS, 0x3, 0x6200, 0, 0x80);
            write_section(
                &mut buf,
                shoff + 256,
                18,
                3,
                0,
                0,
                shstr_offset as u64,
                shstr.len() as u64,
            );
        } else {
            write_section(&mut buf, shoff + 64, 1, SHT_NOBITS, 0x3, 0x6200, 0, 0x80);
            write_section(
                &mut buf,
                shoff + 128,
                6,
                3,
                0,
                0,
                shstr_offset as u64,
                shstr.len() as u64,
            );
        }
        buf[shstr_offset..].copy_from_slice(shstr);
        buf
    }

    #[test]
    fn uses_text_and_data_sections_from_later_load_segments() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("fixture");
        fs::write(&exe, multi_load_elf_fixture(ET_EXEC, true)).unwrap();
        let layout = executable_layout(&exe, &[]).unwrap();
        assert_eq!((layout.code_start, layout.code_end), (0x1000, 0x1400));
        assert_eq!((layout.data_start, layout.data_end), (0x6000, 0x6180));
        assert_eq!((layout.bss_start, layout.bss_end), (0x6200, 0x6280));

        fs::write(&exe, multi_load_elf_fixture(ET_DYN, true)).unwrap();
        let maps = vec![MapEntry {
            start: 0x501000,
            end: 0x502000,
            perms: "r-xp".to_string(),
            offset: 0,
            device: "00:00".to_string(),
            inode: 1,
            pathname: exe.to_string_lossy().to_string(),
        }];
        let layout = executable_layout(&exe, &maps).unwrap();
        assert_eq!((layout.code_start, layout.code_end), (0x501000, 0x501400));
        assert_eq!((layout.data_start, layout.data_end), (0x506000, 0x506180));
    }

    #[test]
    fn aggregates_all_writable_loads_without_data_sections() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("fixture");
        fs::write(&exe, multi_load_elf_fixture(ET_EXEC, false)).unwrap();
        let layout = executable_layout(&exe, &[]).unwrap();
        assert_eq!((layout.code_start, layout.code_end), (0x1000, 0x1400));
        assert_eq!((layout.data_start, layout.data_end), (0x3000, 0x6200));
        assert_eq!((layout.bss_start, layout.bss_end), (0x6200, 0x6280));
    }

    #[test]
    fn matches_kernel_escaped_map_pathnames() {
        assert!(path_matches("/tmp/procprism\\012bin", "/tmp/procprism\nbin"));
        assert!(path_matches("/tmp/tab\tname", "/tmp/tab\tname"));
        assert!(path_matches(r"/tmp/back\slash", r"/tmp/back\slash"));
        assert!(path_matches(r"/tmp/literal\012name", r"/tmp/literal\012name"));

        let exe_path = "/tmp/procprism\nbin\\name\t";
        let map_path = "/tmp/procprism\\012bin\\name\t";
        assert!(path_matches(map_path, exe_path));
        assert!(path_matches(&format!("{map_path} (deleted)"), &format!("{exe_path} (deleted)")));
    }
}
