//! Shared AirGlide core.
//!
//! Every platform links this one implementation so the pointer feels identical everywhere:
//! roll compensation, bias estimation, the 1€ filter, the acceleration curve and click rewind,
//! plus the wire protocol and its Noise session.

#![forbid(unsafe_code)]

pub mod accel;
pub mod bias;
pub mod error;
pub mod filter;
pub mod lan;
pub mod laser;
pub mod latency;
pub mod motion;
pub mod packet;
pub mod pairing;
pub mod pointer;
pub mod reliable;
pub mod replay;
pub mod rewind;
pub mod roll;
pub mod session;
pub mod unlock;
pub mod vec3;
pub mod wake;
