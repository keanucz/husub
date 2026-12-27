//! The eleven characters YouTube gives every video. They end up in file names and commands, so they are checked once,
//! here, and nothing else in the program accepts plain text for a video.

use serde::{Deserialize, Serialize};

const LENGTH: usize = 11;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct VideoId(String);

impl VideoId {
    /// Reads an id, or finds the one in a YouTube link.
    pub fn find(text: &str) -> Option<Self> {
        let after = |marker| text.split_once(marker).map(|(_, rest)| rest);
        let start = ["v=", "youtu.be/", "/shorts/", "/live/", "/embed/"].into_iter().find_map(after).unwrap_or(text);
        let id = start.split(['&', '?', '#', '/']).next()?;
        Self::try_from(id.to_owned()).ok()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.0)
    }
}

impl TryFrom<String> for VideoId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
        if text.len() == LENGTH && text.bytes().all(allowed) { Ok(Self(text)) } else { Err("not a YouTube video id") }
    }
}

impl From<VideoId> for String {
    fn from(id: VideoId) -> Self {
        id.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "abcDEF12_-x";

    #[test]
    fn finds_the_id_in_every_kind_of_link() {
        for text in [
            ID.to_owned(),
            format!("https://www.youtube.com/watch?v={ID}&t=10s"),
            format!("https://www.youtube.com/watch?list=PL123&v={ID}"),
            format!("https://youtu.be/{ID}?si=x"),
            format!("https://www.youtube.com/shorts/{ID}"),
            format!("https://www.youtube.com/live/{ID}"),
        ] {
            assert_eq!(VideoId::find(&text).as_ref().map(VideoId::as_str), Some(ID), "{text}");
        }
        assert_eq!(VideoId::find("https://example.com"), None);
    }

    #[test]
    fn refuses_anything_that_could_be_mistaken_for_a_path_or_an_option() {
        for bad in ["", "short", "abcDEF12_-x&list=1", "../../etc/pw", "--exec=rm x", "abcDEF12_-é"] {
            assert!(VideoId::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }

    #[test]
    fn makes_the_link_to_the_video() {
        let id = VideoId::try_from(ID.to_owned()).unwrap();
        assert_eq!(id.url(), format!("https://www.youtube.com/watch?v={ID}"));
    }
}
