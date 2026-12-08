//! What the window remembers between runs: theme, last page, size. A few
//! `key=value` lines in `%LOCALAPPDATA%\PCTools\window.txt`; anything
//! missing or unreadable falls back to the defaults.

use std::path::PathBuf;

use crate::app::Page;
use crate::theme::ThemeChoice;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub page: Page,
    pub size: [f32; 2],
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            page: Page::Dashboard,
            size: [1240.0, 820.0],
            maximized: false,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        pctools_core::data_dir().join("window.txt")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.render());
    }

    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "theme" => s.theme = ThemeChoice::from_name(value).unwrap_or(s.theme),
                "page" => s.page = Page::from_name(value).unwrap_or(s.page),
                "width" => s.size[0] = value.parse::<f32>().unwrap_or(s.size[0]).clamp(900.0, 8000.0),
                "height" => s.size[1] = value.parse::<f32>().unwrap_or(s.size[1]).clamp(600.0, 8000.0),
                "maximized" => s.maximized = value == "1",
                _ => {}
            }
        }
        s
    }

    fn render(&self) -> String {
        format!(
            "theme={}\npage={}\nwidth={:.0}\nheight={:.0}\nmaximized={}\n",
            self.theme.name(),
            self.page.title(),
            self.size[0],
            self.size[1],
            u8::from(self.maximized)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_junk() {
        let s = Settings {
            theme: ThemeChoice::Dark,
            page: Page::Storage,
            size: [1500.0, 900.0],
            maximized: true,
        };
        assert_eq!(Settings::parse(&s.render()), s);
        let junk = Settings::parse("width=12\nheight=abc\npage=Nope\n=\nnonsense");
        assert_eq!((junk.size, junk.page), ([900.0, 820.0], Page::Dashboard));
    }
}
