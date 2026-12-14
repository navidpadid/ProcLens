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

fn path_matches(map_path: &str, exe_path: &str) -> bool {
    normalize_path(map_path) == normalize_path(exe_path)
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

fn parse_executable(bytes: &[u8], maps: &[MapEntry], exe_path: &str) -> Option<ExecutableLayout> {
    let elf = match Object::parse(bytes) {
        Ok(Object::Elf(elf)) => elf,
        _ => return None,
    };
    let bias = load_bias(&elf, maps, exe_path)?;
    let mut layout = ExecutableLayout::default();
    let mut first_load_vaddr = u64::MAX;
    let mut code_set = false;
    let mut data_set = false;

    for load in elf.program_headers.iter().filter(|ph| ph.p_type == PT_LOAD) {
        first_load_vaddr = first_load_vaddr.min(page_start(load.p_vaddr));
        let start = bias.saturating_add(load.p_vaddr);
        if load.p_flags & PF_X != 0 && !code_set {
            layout.code_start = start;
            layout.code_end = start.saturating_add(load.p_memsz.max(load.p_filesz));
            code_set = true;
        }
        if load.p_flags & PF_W != 0 && !data_set {
            layout.data_start = start;
            layout.data_end = start.saturating_add(load.p_filesz);
            data_set = true;
        }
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
}
