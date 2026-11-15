//! Build-time DOM and CSS rules, without the native reference host.

use exact_plan::Plan;
use exact_runner::{DataSource, Runner};

#[path = "host/fonts.rs"]
pub mod fonts;
use fonts::font_names;
#[path = "document.rs"]
pub mod document;
#[path = "element.rs"]
mod element;
use element::{host_css, in_button, props_for, svg_props, tag_for};
#[path = "roles.rs"]
mod roles;
pub use roles::implicit_role;
#[path = "projection_looks.rs"]
mod mode;
#[path = "template.rs"]
pub mod template;
use crate::projection_layers as layers;

use crate::browser::browser_kernel;
