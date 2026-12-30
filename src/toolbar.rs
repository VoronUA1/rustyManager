//! The bar over the desktop, in a process of its own.

/// Shows the bar until it is closed or switched off in the settings.
#[cfg(not(test))]
pub fn run(_world: crate::pages::World) -> windows::core::Result<()> {
    Ok(())
}
