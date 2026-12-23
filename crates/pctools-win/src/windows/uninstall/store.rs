//! Store / MSIX packages registered for the current user.

use windows::ApplicationModel::{Package, PackageSignatureKind};
use windows::Management::Deployment::PackageManager;
use windows::core::HSTRING;

use pctools_core::uninstall::{Installer, Program, Source};

pub fn packages() -> anyhow::Result<Vec<Program>> {
    // An empty security id means "the current user" and needs no elevation.
    let found = PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new())?;
    Ok(found.into_iter().filter_map(|p| package(&p).ok()).collect())
}

fn package(p: &Package) -> anyhow::Result<Program> {
    let id = p.Id()?;
    let v = id.Version()?;
    let text = |s: windows::core::Result<HSTRING>| s.ok().map(|s| s.to_string_lossy()).filter(|s| !s.is_empty());
    let system = p.SignatureKind().is_ok_and(|k| k == PackageSignatureKind::System);
    let hidden = system || p.IsFramework()? || p.IsResourcePackage()?;
    // Display names and paths are resolved from the package's resources, which
    // is the slow part, so hidden packages keep their identity name instead.
    let (display_name, publisher, location, logo) = if hidden {
        (None, None, None, None)
    } else {
        let logo = p.Logo().and_then(|uri| uri.AbsoluteUri());
        (
            text(p.DisplayName()),
            text(p.PublisherDisplayName()),
            text(p.InstalledPath()),
            text(logo),
        )
    };
    // The logo arrives as "file:///C:/Program Files/WindowsApps/.../Logo.png".
    let icon = logo.map(|uri| {
        let path = uri.strip_prefix("file:///").or_else(|| uri.strip_prefix("file://")).unwrap_or(&uri);
        path.replace("%20", " ").replace('/', "\\")
    });
    let name = display_name.unwrap_or(id.Name()?.to_string_lossy());

    Ok(Program {
        name,
        version: Some(format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision)),
        publisher,
        source: Source::Store,
        key: id.FullName()?.to_string_lossy(),
        install_location: location,
        uninstall_string: None,
        quiet_uninstall_string: None,
        icon,
        estimated_size_kib: None,
        installed: None,
        installer: Installer::Msix,
        hidden,
        no_remove: false,
        broken: false,
    })
}
