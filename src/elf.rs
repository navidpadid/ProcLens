use crate::procfs::MapEntry;
use goblin::elf::header::{ET_DYN, ET_EXEC};
use goblin::elf::program_header::{PF_W, PF_X, PT_LOAD};
use goblin::elf::section_header::SHT_NOBITS;
use goblin::Object;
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

fn page_start(value: u64) -> u64 {
    let configured = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let page_size = if configured > 0 { configured as u64 } else { 4096 };
    value / page_size * page_size
}

fn normalize_path(value: &str) -> &str {
    value.strip_suffix(" (deleted)").unwrap_or(value)
}

fn escape_maps_path(value: &str) -> String {
    value.replace('\n', "\\012")
}

fn path_matches(map_path: &str, exe_path: &str) -> bool {
    let map_path = normalize_path(map_path);
    let exe_path = normalize_path(exe_path);
    map_path == exe_path || map_path == normalize_path(&escape_maps_path(exe_path))
}

fn load_bias(elf: &goblin::elf::Elf, maps: &[MapEntry], exe_path: &str) -> Option<u64> {
    if elf.header.e_type == ET_EXEC {
        return Some(0);
    }
    if elf.header.e_type != ET_DYN {
        return None;
    }
    for load in elf.program_headers.iter().filter(|ph| ph.p_type == PT_LOAD) {
        if let Some(map) = maps.iter().find(|entry| {
            entry.offset == page_start(load.p_offset) && path_matches(&entry.pathname, exe_path)
        }) {
            return Some(map.start.saturating_sub(page_start(load.p_vaddr)));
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

fn parse_executable(bytes: &[u8], maps: &[MapEntry], exe_path: &str) -> Option<ExecutableLayout> {
    let elf = match Object::parse(bytes) {
        Ok(Object::Elf(elf)) => elf,
        _ => return None,
    };
    let bias = load_bias(&elf, maps, exe_path)?;
    let mut layout = ExecutableLayout::default();
    let mut first_load_vaddr = u64::MAX;
    let mut code_start = u64::MAX;
    let mut code_end = 0u64;
    let mut data_start = u64::MAX;
    let mut data_end = 0u64;

    for load in elf.program_headers.iter().filter(|ph| ph.p_type == PT_LOAD) {
        first_load_vaddr = first_load_vaddr.min(page_start(load.p_vaddr));
        let start = bias.saturating_add(load.p_vaddr);
        if load.p_flags & PF_X != 0 {
            code_start = code_start.min(start);
            code_end = code_end.max(start.saturating_add(load.p_memsz.max(load.p_filesz)));
        }
        if load.p_flags & PF_W != 0 {
            data_start = data_start.min(start);
            data_end = data_end.max(start.saturating_add(load.p_filesz));
        }
    }

    if let Some((start, end)) = named_section_range(&elf, ".text") {
        layout.code_start = bias.saturating_add(start);
        layout.code_end = bias.saturating_add(end);
    } else if code_start != u64::MAX {
        layout.code_start = code_start;
        layout.code_end = code_end;
    }
    if let Some((start, end)) = named_section_range(&elf, ".data") {
        layout.data_start = bias.saturating_add(start);
        layout.data_end = bias.saturating_add(end);
    } else if data_start != u64::MAX {
        layout.data_start = data_start;
        layout.data_end = data_end;
    }

    if first_load_vaddr != u64::MAX {
        layout.elf_base = bias.saturating_add(first_load_vaddr);
    }

    if let Some(bss) = elf.section_headers.iter().find(|section| {
        section.sh_type == SHT_NOBITS && elf.shdr_strtab.get_at(section.sh_name) == Some(".bss")
    }) {
        layout.bss_start = bias.saturating_add(bss.sh_addr);
        layout.bss_end = layout.bss_start.saturating_add(bss.sh_size);
        layout.bss_present = true;
    }

    Some(layout)
}

pub fn executable_layout(exe_link: &Path, maps: &[MapEntry]) -> Option<ExecutableLayout> {
    let bytes = std::fs::read(exe_link).ok()?;
    let exe_path = std::fs::read_link(exe_link)
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|_| exe_link.to_string_lossy().to_string());
    parse_executable(&bytes, maps, &exe_path)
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
        assert!(path_matches("/tmp/proclens\\012bin", "/tmp/proclens\nbin"));
        assert!(path_matches("/tmp/tab\tname", "/tmp/tab\tname"));
        assert!(path_matches(r"/tmp/back\slash", r"/tmp/back\slash"));
        assert!(path_matches(r"/tmp/literal\012name", r"/tmp/literal\012name"));

        let exe_path = "/tmp/proclens\nbin\\name\t";
        let map_path = "/tmp/proclens\\012bin\\name\t";
        assert!(path_matches(map_path, exe_path));
        assert!(path_matches(&format!("{map_path} (deleted)"), &format!("{exe_path} (deleted)")));
    }
}
