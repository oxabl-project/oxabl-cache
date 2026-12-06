//! Keyset paging for the audit views: rows come newest first, ordered by their `id`, and the
//! cursor in the query string (`?before=<id>`) is the id of the last row of the page before.
//!
//! The id is the key, not `created_at`: it is unique, so no two rows tie, and the database gives
//! it in insert order, so it never depends on the clock of the app node that wrote the row.

/// Rows on one page of an audit view.
pub const PAGE_SIZE: u64 = 50;

#[laravel::query]
pub struct CursorQuery {
    pub before: Option<String>,
}

/// The cursor in the query string: `None` for the newest page. Anything but the canonical text of
/// a positive id is a 404.
pub fn parse(text: Option<&str>) -> laravel::Result<Option<i64>> {
    let Some(text) = text else {
        return Ok(None);
    };
    match text.parse::<i64>() {
        Ok(id) if id >= 1 && id.to_string() == text => Ok(Some(id)),
        _ => Err(laravel::abort(404)),
    }
}

/// Splits rows read with a limit of `PAGE_SIZE + 1` into the page and the cursor of the page
/// older than it, which exists only when the extra row did.
pub fn split<T>(mut rows: Vec<T>, id: impl Fn(&T) -> i64) -> (Vec<T>, Option<String>) {
    let more = rows.len() as u64 > PAGE_SIZE;
    rows.truncate(PAGE_SIZE as usize);
    let older = match (more, rows.last()) {
        (true, Some(last)) => Some(id(last).to_string()),
        _ => None,
    };

    (rows, older)
}
