//! Leaves out the installed fonts misty cannot draw: a font that has a
//! character but keeps its shape in a format misty does not read (macOS's
//! bitmaps of Chinese) would be chosen for the text, and show nothing.

use glyphon::fontdb::{Database, ID};

// ========================================================================
// Constants
// ========================================================================

/// The tables a font keeps its glyphs in that misty can draw: outlines,
/// then color images.
const DRAWN_TABLES: [&[u8]; 5] = [b"glyf", b"CFF ", b"CFF2", b"sbix", b"CBDT"];

/// What a font collection, a file of several faces, starts with.
const COLLECTION_TAG: &[u8] = b"ttcf";

/// Where a collection says how many faces it has.
const COLLECTION_COUNT: usize = 8;

/// Where a collection's list of its faces' offsets starts.
const COLLECTION_OFFSETS: usize = 12;

/// The bytes of an offset in that list.
const OFFSET_LEN: usize = 4;

/// Where a face says how many tables it has, from its start.
const TABLE_COUNT: usize = 4;

/// Where a face's list of tables starts, from its start.
const TABLE_RECORDS: usize = 12;

/// The bytes a table takes in that list, its name first.
const RECORD_LEN: usize = 16;

/// Where a table's length is among them.
const RECORD_LENGTH: usize = 12;

/// The bytes of a table's name.
const TAG_LEN: usize = 4;

// ========================================================================
// Functions
// ========================================================================

/// Removes from `db` every face misty cannot draw.
pub(super) fn retain(db: &mut Database) {
    let undrawable: Vec<ID> = db
        .faces()
        .filter(|face| {
            db.with_face_data(face.id, is_undrawable)
                .unwrap_or_default()
        })
        .map(|face| face.id)
        .collect();
    for id in undrawable {
        db.remove_face(id);
    }
}

/// Whether face `index` of the font file `data` has nothing in any table
/// misty draws; `false` for a file it cannot read.
fn is_undrawable(data: &[u8], index: u32) -> bool {
    let Some(tables) = tables(data, index) else {
        return false;
    };
    !tables
        .iter()
        .any(|(tag, length)| *length > 0 && DRAWN_TABLES.contains(tag))
}

/// The name and length of each table of face `index` in the font file
/// `data`, or `None` when there is no such face or the file is cut short.
pub(super) fn tables(data: &[u8], index: u32) -> Option<Vec<(&[u8], u32)>> {
    let start = match data.starts_with(COLLECTION_TAG) {
        true if index >= read_u32(data, COLLECTION_COUNT)? => return None,
        true => read_u32(data, COLLECTION_OFFSETS + index as usize * OFFSET_LEN)? as usize,
        false => 0,
    };
    let face = data.get(start..)?;
    let count = face.get(TABLE_COUNT..TABLE_COUNT + size_of::<u16>())?;
    let count = u16::from_be_bytes(count.try_into().ok()?) as usize;
    (0..count)
        .map(|record| {
            let at = TABLE_RECORDS + record * RECORD_LEN;
            Some((
                face.get(at..at + TAG_LEN)?,
                read_u32(face, at + RECORD_LENGTH)?,
            ))
        })
        .collect()
}

/// The number at `at` in `data`, as font files write it.
fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + size_of::<u32>())?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphon::fontdb::Source;

    use super::*;

    /// A font misty draws.
    const FONT: &[u8] = include_bytes!("../../tests/fonts/MistyTestSans-Regular.ttf");

    /// Where [`FONT`]'s list of tables names its outlines.
    fn outlines_record() -> usize {
        FONT.windows(TAG_LEN)
            .position(|tag| tag == b"glyf")
            .expect("the font has outlines")
    }

    /// [`FONT`] with its glyphs in macOS's bitmap table in place of its
    /// outlines.
    fn bitmap_font() -> Vec<u8> {
        let mut data = FONT.to_vec();
        let at = outlines_record();
        data[at..at + TAG_LEN].copy_from_slice(b"bdat");
        data
    }

    /// A collection of `faces`, laid out one after the other.
    fn collection(faces: &[&[u8]]) -> Vec<u8> {
        let mut data = COLLECTION_TAG.to_vec();
        data.extend([0, 1, 0, 0]);
        data.extend((faces.len() as u32).to_be_bytes());
        let mut offset = COLLECTION_OFFSETS + faces.len() * OFFSET_LEN;
        for face in faces {
            data.extend((offset as u32).to_be_bytes());
            offset += face.len();
        }
        data.extend(faces.concat());
        data
    }

    #[test]
    fn test_only_a_font_with_no_outlines_misty_draws_is_left_out() {
        let mut db = Database::new();
        db.load_font_source(Source::Binary(Arc::new(FONT)));
        let kept = db.faces().next().expect("the font loads").id;
        db.load_font_source(Source::Binary(Arc::new(bitmap_font())));
        assert_eq!(db.len(), 2, "both have characters, so both load");
        retain(&mut db);
        assert_eq!(db.faces().map(|face| face.id).collect::<Vec<_>>(), [kept]);
    }

    #[test]
    fn test_empty_outlines_are_none() {
        let mut data = FONT.to_vec();
        let at = outlines_record() + RECORD_LENGTH;
        assert!(!is_undrawable(&data, 0));
        data[at..at + size_of::<u32>()].fill(0);
        assert!(is_undrawable(&data, 0));
    }

    #[test]
    fn test_each_face_of_a_collection_is_judged_by_its_own_tables() {
        let data = collection(&[FONT, &bitmap_font()]);
        assert!(!is_undrawable(&data, 0));
        assert!(is_undrawable(&data, 1));
        assert!(!is_undrawable(&data, 2), "no such face");
        assert!(!is_undrawable(&data[..20], 1), "cut short");
    }
}
