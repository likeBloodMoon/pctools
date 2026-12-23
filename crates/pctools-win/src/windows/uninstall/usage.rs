//! When each program was last opened, and whether it is running now.

use std::collections::HashMap;

use pctools_core::uninstall::facts::{
    Facts, Owners, expand_known_folder, match_shortcut, name_key, package_family, parse_record, record, rot13,
};
use pctools_core::uninstall::leftovers::Roots;
use pctools_core::uninstall::{Program, Source};

/// Takes a fraction of a second.
pub fn gather(apps: &[Program], roots: &Roots) -> Vec<Facts> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};

    let owners = Owners::new(apps, roots);
    let mut facts = vec![Facts::default(); apps.len()];
    let families: HashMap<String, usize> = apps
        .iter()
        .enumerate()
        .filter(|(_, app)| app.source == Source::Store)
        .filter_map(|(index, app)| Some((package_family(&app.key)?, index)))
        .collect();
    let names: Vec<(String, usize)> = apps
        .iter()
        .enumerate()
        .filter(|(_, app)| app.source != Source::Store)
        .map(|(index, app)| (name_key(&app.name), index))
        .filter(|(name, _)| !name.is_empty())
        .collect();

    // UserAssist: what was opened from the shell, and when.
    let user_assist = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for guid in ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"] {
        let Ok(count) = hkcu.open_subkey_with_flags(format!(r"{user_assist}\{guid}\Count"), KEY_READ) else {
            continue;
        };
        for (name, value) in count.enum_values().flatten() {
            let Some((launches, last)) = parse_record(&value.bytes) else {
                continue;
            };
            let path = rot13(&name);
            let owner = match path.split_once('!') {
                // A Store app's user model ID: "Family_publisherid!App".
                Some((family, _)) if !path.contains('\\') => families.get(&family.to_lowercase()).copied(),
                // Shortcuts on the Start menu, taskbar or desktop: match by name.
                _ if path.to_ascii_lowercase().ends_with(".lnk") => {
                    let file = path.rsplit('\\').next().unwrap_or(&path);
                    match_shortcut(&file[..file.len() - 4], &names)
                }
                _ => owners.of(&expand_known_folder(&path, roots)),
            };
            if let Some(index) = owner {
                record(&mut facts[index], launches, last);
            }
        }
    }
    for (id, _, name) in super::runner::processes() {
        if let Some(index) = super::runner::process_path(id).and_then(|path| owners.of(&path))
            && !facts[index].running.contains(&name)
        {
            facts[index].running.push(name);
        }
    }
    facts
}
