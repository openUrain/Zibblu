#[cfg(feature = "client")]
pub mod assistant;
#[cfg(feature = "client")]
pub mod assistant_extract;

#[cfg(feature = "client")]
mod client;
#[cfg(feature = "client")]
pub use client::*;

#[cfg(all(windows, feature = "client"))]
pub mod dpapi;

#[cfg(all(feature = "client", target_os = "ios"))]
pub mod keychain;

#[cfg(all(feature = "client", any(target_os = "android", all(target_os = "linux", feature = "desktop-secrets"))))]
pub mod platform_secrets;

#[cfg(feature = "private-chat")]
pub mod private_chat;

mod protocol;
pub use protocol::*;
