use alloc::boxed::Box;
use unicode_properties::emoji::{
    EmojiStatus, UnicodeEmoji as _, is_regional_indicator,
};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

// Keep the 32-byte cell, allocating only for long clusters. The low six
// bits give a hard bound even for unlimited streams of combining marks.
const INLINE: usize = 15;
#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(align(8))]
enum Contents {
    Inline([u8; INLINE]),
    Long(Box<[u8; LEN_BITS as usize]>),
}

const IS_WIDE: u8 = 0b1000_0000;
const IS_WIDE_CONTINUATION: u8 = 0b0100_0000;
const LEN_BITS: u8 = 0b0011_1111;

/// Represents a single terminal cell.
#[derive(Clone, Debug, Eq)]
pub struct Cell {
    contents: Contents,
    len: u8,
    attrs: crate::attrs::Attrs,
}
const _: () = assert!(core::mem::size_of::<Cell>() == 32);

impl PartialEq<Self> for Cell {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        if self.attrs != other.attrs {
            return false;
        }
        self.contents() == other.contents()
    }
}

impl Cell {
    pub(crate) const DEFAULT: Self = Self::new();

    pub(crate) const fn new() -> Self {
        Self {
            contents: Contents::Inline([0; INLINE]),
            len: 0,
            attrs: crate::attrs::Attrs::new(),
        }
    }

    fn len(&self) -> usize {
        usize::from(self.len & LEN_BITS)
    }

    pub(crate) fn set(&mut self, c: char, a: crate::attrs::Attrs) {
        self.clear(a);
        self.append_char(0, c);
        // if we're setting a single character, we can just look at that one
        // character to determine the cell width
        self.set_wide(c.width().unwrap_or(1) > 1);
    }

    // Only these emoji components can extend a cell despite having positive
    // standalone width. In particular, a skin tone must follow a valid base.
    pub(crate) fn joins_emoji(&self, c: char) -> bool {
        let text = self.contents();
        // Fall back to an independent cell rather than dropping a visible
        // character if a nonstandard joiner sequence exceeds the limit.
        if text.len() + c.len_utf8() > usize::from(LEN_BITS) {
            return false;
        }
        if is_regional_indicator(c) {
            return text.len() == c.len_utf8()
                && text.chars().next().is_some_and(is_regional_indicator);
        }
        if matches!(c, '\u{1f3fb}'..='\u{1f3ff}') {
            let base = text.strip_suffix('\u{fe0f}').unwrap_or(text);
            return base.chars().next_back().is_some_and(|ch| {
                matches!(
                    ch.emoji_status(),
                    EmojiStatus::EmojiModifierBase
                        | EmojiStatus::EmojiPresentationAndModifierBase
                )
            });
        }
        let Some(before) = text.strip_suffix('\u{200d}') else {
            return false;
        };
        let base = before
            .chars()
            .rev()
            .find(|ch| !matches!(ch, '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}'));
        c.is_emoji_char()
            && base.is_some_and(|ch| {
                !ch.is_ascii()
                    && !is_regional_indicator(ch)
                    && ch.is_emoji_char()
            })
    }

    pub(crate) fn append(&mut self, c: char, join: bool, can_widen: bool) {
        let len = self.len();
        if len + c.len_utf8() > usize::from(LEN_BITS) {
            return;
        }
        if len == 0 {
            self.append_char(0, ' ');
        }

        let keycap = c == '\u{20e3}'
            && matches!(
                self.contents().as_bytes(),
                [b'0'..=b'9' | b'#' | b'*']
            );
        self.append_char(self.len(), c);
        if can_widen
            && (join
                || keycap
                || (c == '\u{fe0f}' && self.contents().width() > 1))
        {
            self.set_wide(true);
        }
    }

    fn append_char(&mut self, start: usize, c: char) {
        if start + c.len_utf8() > INLINE
            && matches!(self.contents, Contents::Inline(_))
        {
            let mut bytes = Box::new([0; LEN_BITS as usize]);
            bytes[..start].copy_from_slice(self.contents().as_bytes());
            self.contents = Contents::Long(bytes);
        }
        let bytes: &mut [u8] = match &mut self.contents {
            Contents::Inline(bytes) => bytes,
            Contents::Long(bytes) => bytes.as_mut(),
        };
        c.encode_utf8(&mut bytes[start..]);
        self.len += u8::try_from(c.len_utf8()).unwrap();
    }

    pub(crate) fn clear(&mut self, attrs: crate::attrs::Attrs) {
        if matches!(self.contents, Contents::Long(_)) {
            self.contents = Contents::Inline([0; INLINE]);
        }
        self.len = 0;
        self.attrs = attrs;
    }

    /// Returns the text contents of the cell.
    ///
    /// Can include combining characters or a multi-codepoint emoji.
    // Since contents has been constructed by appending chars encoded as UTF-8 it will be valid UTF-8
    #[allow(clippy::missing_panics_doc)]
    #[must_use]
    pub fn contents(&self) -> &str {
        let bytes: &[u8] = match &self.contents {
            Contents::Inline(bytes) => bytes,
            Contents::Long(bytes) => bytes.as_ref(),
        };
        core::str::from_utf8(&bytes[..self.len()]).unwrap()
    }

    /// Returns whether the cell contains any text data.
    #[must_use]
    pub fn has_contents(&self) -> bool {
        self.len() > 0
    }

    /// Returns whether the text data in the cell represents a wide character.
    #[must_use]
    pub fn is_wide(&self) -> bool {
        self.len & IS_WIDE != 0
    }

    /// Returns whether the cell contains the second half of a wide character
    /// (in other words, whether the previous cell in the row contains a wide
    /// character)
    #[must_use]
    pub fn is_wide_continuation(&self) -> bool {
        self.len & IS_WIDE_CONTINUATION != 0
    }

    fn set_wide(&mut self, wide: bool) {
        if wide {
            self.len |= IS_WIDE;
        } else {
            self.len &= !IS_WIDE;
        }
    }

    pub(crate) fn set_wide_continuation(&mut self, wide: bool) {
        if wide {
            self.len |= IS_WIDE_CONTINUATION;
        } else {
            self.len &= !IS_WIDE_CONTINUATION;
        }
    }

    pub(crate) fn attrs(&self) -> &crate::attrs::Attrs {
        &self.attrs
    }

    /// Returns the foreground color of the cell.
    #[must_use]
    pub fn fgcolor(&self) -> crate::Color {
        self.attrs.fgcolor
    }

    /// Returns the background color of the cell.
    #[must_use]
    pub fn bgcolor(&self) -> crate::Color {
        self.attrs.bgcolor
    }

    /// Returns whether the cell should be rendered with the bold text
    /// attribute.
    #[must_use]
    pub fn bold(&self) -> bool {
        self.attrs.bold()
    }

    /// Returns whether the cell should be rendered with the dim text
    /// attribute.
    #[must_use]
    pub fn dim(&self) -> bool {
        self.attrs.dim()
    }

    /// Returns whether the cell should be rendered with the italic text
    /// attribute.
    #[must_use]
    pub fn italic(&self) -> bool {
        self.attrs.italic()
    }

    /// Returns whether the cell should be rendered with the underlined text
    /// attribute.
    #[must_use]
    pub fn underline(&self) -> bool {
        self.attrs.underline()
    }

    /// Returns whether the cell should be rendered with the inverse text
    /// attribute.
    #[must_use]
    pub fn inverse(&self) -> bool {
        self.attrs.inverse()
    }
}
