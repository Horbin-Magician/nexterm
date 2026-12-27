//! Convert only PTY text. Keyboard control codes, mouse packets and
//! terminal reports are already encoded and must pass through byte-for-byte.
use std::borrow::Cow;

use encoding_rs::{Decoder, GB18030, GBK};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoding {
    #[default]
    Utf8,
    Gbk,
    Gb18030,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Gbk => "GBK",
            Self::Gb18030 => "GB18030",
        }
    }

    fn legacy(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Self::Utf8 => None,
            Self::Gbk => Some(GBK),
            Self::Gb18030 => Some(GB18030),
        }
    }

    /// Reject the entire commit when it cannot be represented. In particular
    /// never send the HTML numeric escape fallback to a command interpreter.
    pub fn encode(self, text: &str) -> Option<Vec<u8>> {
        if let Some(encoding) = self.legacy() {
            let (bytes, _, replaced) = encoding.encode(text);
            (!replaced).then(|| bytes.into_owned())
        } else {
            Some(text.as_bytes().to_vec())
        }
    }
}

pub struct Codec(Option<Decoder>);

impl Codec {
    pub fn new(encoding: Encoding) -> Self {
        Self(
            encoding
                .legacy()
                .map(|enc| enc.new_decoder_without_bom_handling()),
        )
    }

    /// The VT parser is already an incremental UTF-8 decoder. In legacy
    /// sessions keep a single streaming decoder until this PTY reaches EOF.
    pub fn decode<'b>(&mut self, bytes: &'b [u8], last: bool) -> Cow<'b, [u8]> {
        let Some(decoder) = self.0.as_mut() else {
            return Cow::Borrowed(bytes);
        };
        let mut text = String::with_capacity(decoder.max_utf8_buffer_length(bytes.len()).unwrap());
        let (_, read, _) = decoder.decode_to_string(bytes, &mut text, last);
        debug_assert_eq!(read, bytes.len());
        Cow::Owned(text.into_bytes())
    }
}
