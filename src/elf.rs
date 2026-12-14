use crate::procfs::MapEntry;
use goblin::elf::header::{ET_DYN, ET_EXEC};
use goblin::elf::program_header::PT_LOAD;
use goblin::elf::section_header::SHT_NOBITS;
use goblin::Object;
use std::path::Path;

fn page_start(value: u64) -> u64 {
    value & !4095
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
    let load = elf.program_headers.iter().find(|ph| ph.p_type == PT_LOAD)?;
    let map = maps.iter().find(|entry| {
        entry.offset == page_start(load.p_offset) && path_matches(&entry.pathname, exe_path)
    })?;
    Some(map.start.saturating_sub(page_start(load.p_vaddr)))
}

fn parse_bss(bytes: &[u8], maps: &[MapEntry], exe_path: &str) -> Option<(u64, u64)> {
    let elf = match Object::parse(bytes) {
        Ok(Object::Elf(elf)) => elf,
        _ => return None,
    };
    let bss = elf.section_headers.iter().find(|section| {
        section.sh_type == SHT_NOBITS && elf.shdr_strtab.get_at(section.sh_name) == Some(".bss")
    })?;
    let bias = load_bias(&elf, maps, exe_path)?;
    let start = bias.saturating_add(bss.sh_addr);
    let end = start.saturating_add(bss.sh_size);
    Some((start, end))
}

pub fn exact_bss_range(exe_link: &Path, maps: &[MapEntry]) -> Option<(u64, u64)> {
    let bytes = std::fs::read(exe_link).ok()?;
    let exe_path = std::fs::read_link(exe_link)
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|_| exe_link.to_string_lossy().to_string());
    parse_bss(&bytes, maps, &exe_path)
}

pub fn bss_range(pid: &str) -> Option<(u64, u64)> {
    let maps = crate::procfs::read_maps(pid).ok()?;
    let exe_link = crate::config::proc_root().join(pid).join("exe");
    exact_bss_range(&exe_link, &maps)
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
        let phnum = 1usize;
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
            pathname: exe.to_string_lossy().to_string(),
        }];
        assert_eq!(exact_bss_range(&exe, &maps), Some((0x504000, 0x504100)));
    }
}
