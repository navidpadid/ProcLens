use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap_complete::Shell;

fn main() -> io::Result<()> {
    let output =
        env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("build/assets"));
    fs::create_dir_all(&output)?;

    let mut command = procprism::cli::command();
    for shell in [Shell::Bash, Shell::Zsh, Shell::Fish, Shell::Elvish, Shell::PowerShell] {
        clap_complete::generate_to(shell, &mut command, "procprism", &output)?;
    }

    let man_dir = output.join("man");
    fs::create_dir_all(&man_dir)?;
    let mut man = Vec::new();
    clap_mangen::Man::new(command).render(&mut man)?;
    fs::write(man_dir.join("procprism.1"), man)?;

    for entry in fs::read_dir(&output)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            print_generated(&entry.path());
        }
    }
    print_generated(&man_dir.join("procprism.1"));
    Ok(())
}

fn print_generated(path: &Path) {
    println!("{}", path.display());
}
