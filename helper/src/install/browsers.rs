//! Telling the browsers where husub is. Each of them looks for a small file in a folder of its own. On Windows a key in
//! the registry says where that file is instead.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::json;

use crate::{
    config::Config,
    system::{Account, System, under},
};

/// What the extension calls us.
const NAME: &str = "local.husub";

/// Each family has its own way of saying which extension may talk to us. Nobody else may.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Family {
    Firefox,
    Chrome,
}

/// Where a browser looks for programs that its extensions may talk to.
#[derive(Debug)]
struct Place {
    family: Family,
    /// The browser's own folder, or its key in the registry on Windows. It is there if somebody uses the browser.
    browser: PathBuf,
    /// The folder or key in there that is for programs like us.
    programs: &'static str,
    /// Whether to tell this browser even if nobody seems to use it yet.
    always: bool,
}

/// Tells Firefox and Chrome where husub is, and the other browsers that are used here.
pub fn tell(config: &Config, husub: &Path) -> Result<()> {
    for place in places(&config.account).iter().filter(|place| place.always || system::exists(&place.browser)) {
        let introduction = introduction(place.family, husub)?;
        let problem = || format!("could not tell the browser in {}", place.browser.display());
        system::tell(config, place, &introduction).with_context(problem)?;
    }
    Ok(())
}

/// Takes all of that back.
pub fn forget(config: &Config) -> Result<()> {
    for place in places(&config.account) {
        let problem = || format!("the browser in {} still knows husub", place.browser.display());
        system::forget(config, &place).with_context(problem)?;
    }
    Ok(())
}

fn places(account: &Account) -> Vec<Place> {
    use Family::{Chrome, Firefox};
    let place = |family, name, programs| Place {
        family,
        browser: under(&account.browsers, name),
        programs,
        always: matches!(name, "Mozilla" | "mozilla" | "Google/Chrome" | "google-chrome"),
    };
    let usual = |(family, name)| place(family, name, "NativeMessagingHosts");
    match account.system {
        System::Mac => {
            let others = ["Google/Chrome", "Chromium", "Microsoft Edge", "Vivaldi"].map(|name| (Chrome, name));
            [(Firefox, "Mozilla")].into_iter().chain(others).map(usual).collect()
        }
        System::Linux => {
            let firefox = place(Firefox, "mozilla", "native-messaging-hosts");
            // Firefox 163 and older only look here.
            let older = Place { browser: account.home.join(".mozilla"), ..firefox };
            let firefox = place(Firefox, "mozilla", "native-messaging-hosts");
            let others = ["google-chrome", "chromium", "microsoft-edge", "BraveSoftware/Brave-Browser", "vivaldi"];
            [older, firefox].into_iter().chain(others.map(|name| usual((Chrome, name)))).collect()
        }
        System::Windows => {
            let others = ["Google/Chrome", "Chromium", "Microsoft/Edge"].map(|name| (Chrome, name));
            [(Firefox, "Mozilla")].into_iter().chain(others).map(usual).collect()
        }
    }
}

/// What a browser wants to know about husub. The ids of the extensions are the ones in `extension/build.mjs`.
fn introduction(family: Family, husub: &Path) -> Result<String> {
    let husub = husub.to_str().context("browsers cannot read the name of the folder that husub is in")?;
    let (who, extension) = match family {
        Family::Firefox => ("allowed_extensions", "husub@local"),
        Family::Chrome => ("allowed_origins", "chrome-extension://mjdkbkkkfcdpepahginaibhkadgmipob/"),
    };
    let introduction = json!({
        "name": NAME,
        "description": "Makes English subtitles for YouTube videos",
        "path": husub,
        "type": "stdio",
        who: [extension],
    });
    Ok(serde_json::to_string_pretty(&introduction)?)
}

#[cfg(unix)]
mod system {
    use std::{
        fs, io,
        path::{Path, PathBuf},
    };

    use anyhow::Result;

    use super::{NAME, Place};
    use crate::config::Config;

    pub fn exists(browser: &Path) -> bool {
        browser.is_dir()
    }

    pub fn tell(_: &Config, place: &Place, introduction: &str) -> Result<()> {
        fs::create_dir_all(place.browser.join(place.programs))?;
        Ok(fs::write(file(place), introduction)?)
    }

    pub fn forget(config: &Config, place: &Place) -> Result<()> {
        let file = file(place);
        match fs::remove_file(&file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            done => done?,
        }
        // Folders that are empty now were only made for us.
        let ours = file.ancestors().skip(1).take_while(|&folder| folder != config.account.browsers);
        for folder in ours.take_while(|&folder| folder != config.account.home) {
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        Ok(())
    }

    fn file(place: &Place) -> PathBuf {
        place.browser.join(place.programs).join(format!("{NAME}.json"))
    }
}

#[cfg(windows)]
mod system {
    use std::{fs, path::Path};

    use anyhow::{Context, Result};
    use windows_registry::CURRENT_USER;

    use super::{Family, NAME, Place};
    use crate::config::Config;

    pub fn exists(key: &Path) -> bool {
        key.to_str().is_some_and(|key| CURRENT_USER.open(key).is_ok())
    }

    pub fn tell(config: &Config, place: &Place, introduction: &str) -> Result<()> {
        let folder = config.folder.join("hosts");
        let file = folder.join(if place.family == Family::Firefox { "firefox.json" } else { "chrome.json" });
        fs::create_dir_all(&folder)?;
        fs::write(&file, introduction)?;
        Ok(CURRENT_USER.create(text(&key(place))?)?.set_string("", text(&file)?)?)
    }

    pub fn forget(_: &Config, place: &Place) -> Result<()> {
        let key = key(place);
        if exists(&key) {
            CURRENT_USER.remove_tree(text(&key)?)?;
        }
        Ok(())
    }

    fn key(place: &Place) -> std::path::PathBuf {
        place.browser.join(place.programs).join(NAME)
    }

    fn text(path: &Path) -> Result<&str> {
        path.to_str().context("the registry cannot hold the name of this folder")
    }
}

#[cfg(test)]
pub mod tests {
    #[cfg(unix)]
    use std::fs;

    use serde_json::Value;

    use super::*;

    /// Somebody's account, with everything that belongs to it in one temporary folder.
    pub struct Person {
        pub home: tempfile::TempDir,
        pub config: Config,
    }

    impl Person {
        pub fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let config = Config::at(home.path());
            Self { home, config }
        }

        /// What each browser finds that looks for husub.
        pub fn found(&self) -> Vec<(String, Value)> {
            let find = |place: &Place| {
                let text = read(&place.browser.join(place.programs))?;
                Some((name(&place.browser), serde_json::from_str(&text).unwrap()))
            };
            places(&self.config.account).iter().filter_map(find).collect()
        }

        fn starts_using(&self, browser: &str) {
            let places = places(&self.config.account);
            create(&places.iter().find(|place| name(&place.browser) == browser).unwrap().browser);
        }
    }

    impl Drop for Person {
        fn drop(&mut self) {
            #[cfg(windows)]
            windows_registry::CURRENT_USER.remove_tree(self.config.account.browsers.to_str().unwrap()).ok();
        }
    }

    fn name(browser: &Path) -> String {
        browser.file_name().unwrap().to_str().unwrap().trim_start_matches('.').to_lowercase()
    }

    #[cfg(unix)]
    fn read(programs: &Path) -> Option<String> {
        fs::read_to_string(programs.join("local.husub.json")).ok()
    }

    #[cfg(unix)]
    fn create(browser: &Path) {
        fs::create_dir_all(browser).unwrap();
        fs::write(browser.join("Local State"), "{}").unwrap();
    }

    #[cfg(windows)]
    fn read(programs: &Path) -> Option<String> {
        let key = windows_registry::CURRENT_USER.open(programs.join("local.husub").to_str()?).ok()?;
        Some(std::fs::read_to_string(key.get_string("").unwrap()).unwrap())
    }

    #[cfg(windows)]
    fn create(browser: &Path) {
        windows_registry::CURRENT_USER.create(browser.to_str().unwrap()).unwrap();
    }

    fn account(system: System) -> Account {
        Account::find(system, |name| matches!(name, "HOME" | "USERPROFILE").then(|| "/me".into())).unwrap()
    }

    #[test]
    fn knows_where_every_browser_looks() {
        for (system, expected) in [
            (
                System::Mac,
                &[
                    "/me/Library/Application Support/Mozilla/NativeMessagingHosts",
                    "/me/Library/Application Support/Google/Chrome/NativeMessagingHosts",
                    "/me/Library/Application Support/Chromium/NativeMessagingHosts",
                    "/me/Library/Application Support/Microsoft Edge/NativeMessagingHosts",
                    "/me/Library/Application Support/Vivaldi/NativeMessagingHosts",
                ][..],
            ),
            (
                System::Linux,
                &[
                    // Firefox 163 and older only look in the first one. Newer ones prefer the second.
                    "/me/.mozilla/native-messaging-hosts",
                    "/me/.config/mozilla/native-messaging-hosts",
                    "/me/.config/google-chrome/NativeMessagingHosts",
                    "/me/.config/chromium/NativeMessagingHosts",
                    "/me/.config/microsoft-edge/NativeMessagingHosts",
                    "/me/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts",
                    "/me/.config/vivaldi/NativeMessagingHosts",
                ],
            ),
            (
                System::Windows,
                &[
                    "Software/Mozilla/NativeMessagingHosts",
                    "Software/Google/Chrome/NativeMessagingHosts",
                    "Software/Chromium/NativeMessagingHosts",
                    "Software/Microsoft/Edge/NativeMessagingHosts",
                ],
            ),
        ] {
            let places = places(&account(system));
            let folders: Vec<_> = places.iter().map(|place| place.browser.join(place.programs)).collect();
            assert_eq!(folders, expected.iter().map(PathBuf::from).collect::<Vec<_>>(), "{system:?}");
            for place in places {
                let name = name(&place.browser);
                let is_firefox = name == "mozilla";
                assert_eq!(place.family == Family::Firefox, is_firefox, "{name}");
                assert_eq!(place.always, is_firefox || name.contains("chrome"), "{name}");
            }
        }
    }

    #[test]
    fn firefox_and_chrome_can_start_it_and_nobody_but_our_extension_can_talk_to_it() {
        let person = Person::new();
        let husub = person.home.path().join("a \"folder\"").join("husub");
        tell(&person.config, &husub).unwrap();
        let found = person.found();
        assert_eq!(found.len(), places(&person.config.account).iter().filter(|place| place.always).count());
        for (browser, file) in found {
            assert_eq!((&file["name"], &file["type"]), (&json!("local.husub"), &json!("stdio")));
            assert_eq!(file["path"], json!(husub));
            assert!(!file["description"].as_str().unwrap().is_empty());
            let is_firefox = browser == "mozilla";
            let chrome = json!(["chrome-extension://mjdkbkkkfcdpepahginaibhkadgmipob/"]);
            let (firefox, chrome) =
                if is_firefox { (json!(["husub@local"]), json!(null)) } else { (json!(null), chrome) };
            assert_eq!((&file["allowed_extensions"], &file["allowed_origins"]), (&firefox, &chrome), "{browser}");
        }
    }

    #[test]
    fn other_browsers_hear_of_it_if_somebody_uses_them() {
        let person = Person::new();
        person.starts_using("chromium");
        tell(&person.config, Path::new("/somewhere/husub")).unwrap();
        let mut browsers: Vec<_> = person.found().into_iter().map(|(browser, _)| browser).collect();
        assert!(browsers.contains(&"chromium".to_owned()), "{browsers:?}");
        browsers.retain(|browser| browser != "chromium" && browser != "mozilla" && !browser.contains("chrome"));
        assert!(browsers.is_empty(), "{browsers:?}");
    }

    #[test]
    fn a_newer_place_replaces_the_older_one() {
        let person = Person::new();
        tell(&person.config, Path::new("/old/husub")).unwrap();
        tell(&person.config, Path::new("/new/husub")).unwrap();
        assert!(person.found().iter().all(|(_, file)| file["path"] == "/new/husub"));
    }

    #[test]
    fn takes_it_all_back() {
        let person = Person::new();
        person.starts_using("chromium");
        tell(&person.config, Path::new("/somewhere/husub")).unwrap();
        forget(&person.config).unwrap();
        assert!(person.found().is_empty());
        forget(&person.config).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn leaves_no_folders_behind_but_the_ones_of_others() {
        let person = Person::new();
        person.starts_using("chromium");
        let programs = &places(&person.config.account)[0];
        let other = programs.browser.join(programs.programs).join("somebody.else.json");
        tell(&person.config, Path::new("/somewhere/husub")).unwrap();
        fs::write(&other, "{}").unwrap();
        forget(&person.config).unwrap();
        assert!(other.exists());
        for place in places(&person.config.account) {
            let is_needed = name(&place.browser) == "chromium" || place.browser == programs.browser;
            assert_eq!(place.browser.exists(), is_needed, "{place:?}");
        }
        assert!(person.config.account.settings.exists());
    }

    #[cfg(unix)]
    #[test]
    fn leaves_the_folder_for_everybodys_settings_even_if_nothing_else_is_in_it() {
        let person = Person::new();
        for place in places(&person.config.account) {
            fs::create_dir_all(place.browser).unwrap();
        }
        tell(&person.config, Path::new("/somewhere/husub")).unwrap();
        forget(&person.config).unwrap();
        assert_eq!(fs::read_dir(&person.config.account.browsers).unwrap().count(), 0);
    }
}
