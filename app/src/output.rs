//! The virtual camera other programs see.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use virtualcam::{AppId, FrameRate, ManagedBackend, ManagedCameraManager, MediaFoundationRegistration, PixelFormat, VideoFormat, VirtualCamera, WriteStatus};

use crate::render::{HEIGHT, WIDTH};

const DLL: &str = "virtualcam_mf.dll";

fn err(e: virtualcam::Error) -> anyhow::Error {
    anyhow!("virtual camera: {e}")
}

fn manager() -> Result<ManagedCameraManager> {
    Ok(ManagedCameraManager::for_app(AppId::new(crate::APP_NAME.to_lowercase()).map_err(err)?))
}

fn format() -> VideoFormat {
    VideoFormat::new(PixelFormat::Nv12, WIDTH, HEIGHT, FrameRate::fps(30))
}

/// Whether the machine-wide part is in place.
pub fn installed() -> bool {
    ManagedCameraManager::media_foundation_source().is_some()
}

pub struct Output {
    camera: VirtualCamera,
}

impl Output {
    /// Opens our camera, creating it for this user the first time.
    pub fn open() -> Result<Self> {
        let manager = manager()?;
        let mut id = None;
        for info in manager.list().map_err(err)? {
            let ours = info.backend == ManagedBackend::MediaFoundation && info.name == crate::APP_NAME && info.format == Some(format());
            if ours && id.is_none() {
                id = Some(info.id);
            } else {
                // Left over from an older version with another name or size.
                manager.unregister(info.id).map_err(err)?;
            }
        }
        let id = match id {
            Some(id) => id,
            None => manager.register(MediaFoundationRegistration::single(crate::APP_NAME, format())).map_err(err)?.id,
        };
        Ok(Self { camera: manager.open_registered(id).map_err(err)? })
    }

    /// True while some program is using the camera. Cheap when nobody is.
    pub fn in_use(&mut self) -> Result<bool> {
        self.camera.is_ready().map_err(err)
    }

    pub fn write(&mut self, nv12: &[u8]) -> Result<bool> {
        Ok(self.camera.write_host(nv12).map_err(err)? == WriteStatus::Written)
    }
}

fn install_dir() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("ProgramFiles").context("ProgramFiles")?).join(crate::APP_NAME))
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Installs the camera component machine-wide. Needs administrator rights.
///
/// Windows loads the component inside its own camera service, which cannot read
/// user folders, so it always lives in Program Files.
pub fn install() -> Result<()> {
    let folder = std::env::current_exe()?.parent().context("program folder")?.to_owned();
    // The installer keeps its copy in a subfolder, so it never has to overwrite a file in use.
    let source = Some(folder.join("camera").join(DLL)).filter(|p| p.is_file()).unwrap_or_else(|| folder.join(DLL));
    let target = install_dir()?.join(DLL);
    if !same_file(&source, &target) {
        std::fs::create_dir_all(install_dir()?)?;
        let old = target.with_extension("old");
        let _ = std::fs::remove_file(&old);
        // The camera service may hold the previous version; renaming works anyway.
        if target.exists() {
            std::fs::rename(&target, &old).context("replacing the old camera component")?;
        }
        std::fs::copy(&source, &target).with_context(|| format!("copying {}", source.display()))?;
        let _ = std::fs::remove_file(&old);
    }
    ManagedCameraManager::install_media_foundation_source(&target).map_err(err)
}

/// Removes this user's camera, then the machine-wide component.
pub fn uninstall() -> Result<()> {
    let manager = manager()?;
    for info in manager.list().map_err(err)? {
        manager.unregister(info.id).map_err(err)?;
    }
    ManagedCameraManager::uninstall_media_foundation_source(true).map_err(err)
}
