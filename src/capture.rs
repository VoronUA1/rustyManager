//! Taking a part of the screen, to keep it or to read its text. In a process of its own.

/// `text`: straight to reading the text of the part chosen.
#[cfg(not(test))]
pub fn run(_world: crate::pages::World, _text: bool) -> windows::core::Result<()> {
    Ok(())
}
