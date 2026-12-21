use super::{sidecar_bin_dir, sidecar_models_dir};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;
/// First `.gguf` in the models directory, if one has been downloaded.
pub fn discover_sidecar_model() -> Option<PathBuf> {
    let entries = std::fs::read_dir(sidecar_models_dir()).ok()?;
    let mut models: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
        })
        .collect();
    models.sort();
    models.into_iter().next()
}

fn extract_archive(archive: &Path, destination: &Path) -> Result<()> {
    std::fs::create_dir_all(destination)?;
    let archive_arg = archive.to_string_lossy().into_owned();
    let dest_arg = destination.to_string_lossy().into_owned();

    let tar_status = Command::new("tar")
        .args(["-xf", &archive_arg, "-C", &dest_arg])
        .status();
    if matches!(tar_status, Ok(status) if status.success()) {
        return Ok(());
    }
    let unzip_status = Command::new("unzip")
        .args(["-o", "-q", &archive_arg, "-d", &dest_arg])
        .status();
    if matches!(unzip_status, Ok(status) if status.success()) {
        return Ok(());
    }
    bail!("no working archive extractor found (tried `tar` and `unzip`) for {archive_arg}")
}

/// Copy every extracted file flat into `destination`.
///
/// Release binaries such as `llama-server` are small launchers linked
/// against sibling shared libraries (`libllama-server-impl.so`, `.dll`s),
/// so the whole tree must be installed together, not just the executable.
fn copy_tree_flat(source_dir: &Path, destination: &Path) -> Result<()> {
    for entry in std::fs::read_dir(source_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            copy_tree_flat(&path, destination)?;
        } else if path.is_file()
            && let Some(name) = path.file_name()
        {
            std::fs::copy(&path, destination.join(name))?;
        }
    }
    Ok(())
}

pub(super) fn install_archive(
    archive: PathBuf,
    extracted: PathBuf,
    sidecar_bin: PathBuf,
) -> Result<PathBuf> {
    let install = (|| -> Result<PathBuf> {
        extract_archive(&archive, &extracted)?;
        std::fs::create_dir_all(sidecar_bin_dir())?;
        copy_tree_flat(&extracted, &sidecar_bin_dir())?;
        if !sidecar_bin.is_file() {
            bail!("extracted release contains no llama-server binary");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&sidecar_bin, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(sidecar_bin)
    })();
    if let Err(err) = std::fs::remove_file(&archive) {
        eprintln!("[Runtime] Could not remove runtime archive: {err}");
    }
    if let Err(err) = std::fs::remove_dir_all(&extracted) {
        eprintln!("[Runtime] Could not remove extracted runtime: {err}");
    }
    install
}
