//! Face analysis and live authentication prototype.
//!
//! - `yunet`, `align`, `recognizer`, `quality`, `pipeline`: analysis of an image,
//!   behaving identically to the Python prototype that preceded it (removed;
//!   the reference test checks this against frozen data).
//! - `engine`: the ONNX inference engine (tract by default, ONNX Runtime as an option).
//! - `pool`: inference workers, each with its own loaded models.
//! - `gallery`: templates of each site's people, stored in a redb database.
//! - `live`: the authentication session over an image stream (framing,
//!   active liveness, decision).
//! - `assertion`: the signed result (Ed25519) handed to the application.
//! - `limits`: attempt limit per device and per targeted person.
//! - `metrics`: counters and passive score distribution, for monitoring.
//! - `registry`: catalogue of published models (OCI artifacts) and their download.
//! - `tickets`: one-time session permissions signed by the calling application.

pub mod align;
pub mod assertion;
pub mod device;
pub mod engine;
pub mod gallery;
pub mod i18n;
pub mod limits;
pub mod live;
pub mod liveness;
pub mod metrics;
pub mod models;
pub mod pipeline;
pub mod pool;
pub mod quality;
pub mod recognizer;
pub mod registry;
pub mod server;
pub mod settings;
pub mod tickets;
pub mod trust;
pub mod yunet;
