//! Where documents come from and go to.
//!
//! With the `fs` feature, files on disk by their paths, as ever: read (memory-mapped when big),
//! saved beside the target and renamed over it, chosen in the system's dialogs (`disk`). Without
//! it (the browser), files arrive as handles from the browser's file picker or a drop and are held
//! in memory under a name that stands in for their path; a save goes back through the browser's
//! save picker, or as a download (`memory`). The rest of the app goes through these and doesn't
//! know which.

#[cfg(feature = "fs")]
mod disk;
#[cfg(feature = "fs")]
pub use disk::*;

#[cfg(not(feature = "fs"))]
mod memory;
#[cfg(not(feature = "fs"))]
pub use memory::*;
