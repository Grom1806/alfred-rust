//! Рисование руками Альфреда.
//!
//! - [`scene`], [`svg`]: векторная сцена и разбор малого подмножества SVG (кривые → ломаные,
//!   пределы на размер, фигуры и точки);
//! - [`plan`]: сцена, вписанная в холст, как список мазков (заливка — строками кисти);
//! - [`painter`], [`canvas`]: живопись слоями по образцу и виртуальный холст с оценкой сходства;
//! - [`run`]: исполнение мазков через мышь с прижатием точек к холсту и остановкой при
//!   вмешательстве хозяина;
//! - [`paint`]: живопись в программе с холстом (холст по пикселям, карандаш, цвет и толщина через
//!   UI Automation); [`brush`]: измерение кистей точками;
//!   [`dabs`]: точные цвета пипеткой с полоски красок на своём листе;
//! - [`craft`]: опыты с инструментами программы и рисунок объектами, выученными инструментами;
//! - [`reply`]: получение SVG от мозга с одним повтором;
//! - [`safety`], [`raster`]: проверка «богатого» SVG и рендер в картинку (`resvg`);
//! - [`deliver`]: вставка картинки или SVG в любую программу и сохранение файлов.
//!
//! Мазки мышью — только по прямой просьбе «мышью», «от руки»; обычный путь — готовая картинка.
//!
//! Крейт чистый: мышь, экран и буфер обмена приходят через типажи, настоящие реализации на
//! Windows живут в `alfred-windows`, а тесты идут на подделках и не трогают рабочий стол.

// Геометрия: числа экрана и сцены переводятся между целыми и дробными, одиночные буквы
// `x`, `y`, `w`, `h` в ней обычны, а значения малы и проверены пределами.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::type_complexity,
    clippy::manual_midpoint
)]

pub mod brush;
pub mod canvas;
pub mod craft;
pub mod dabs;
pub mod deliver;
pub mod drag;
pub mod pace;
pub mod paint;
pub mod painter;
pub mod palette;
pub mod plan;
pub mod raster;
pub mod reply;
pub mod run;
pub mod safety;
pub mod scene;
mod sheet;
pub mod svg;
mod wait;

pub use brush::Brushes;
pub use canvas::{Bitmap, score};
pub use craft::{Assignment, Outcome, Picture, Toolbox, craft_in};
pub use dabs::Dabs;
pub use deliver::{
    AppKind, Clip, Content, PasteError, Seen, app_kind, easel, own_window_each, paste, save,
    window_is_app,
};
pub use paint::{DrawError, DrawOptions, Painted, Screen, draw_in_paint, draw_with};
pub use painter::{Painting, Style, paint_plan};
pub use palette::{Reject, find_palette, palette_report};
pub use plan::{CanvasRect, Plan, ScreenPt, Stroke, build_plan};
pub use raster::{Image, render};
pub use reply::{GenError, extract_svg, generate};
pub use run::{DrawIo, Drawn, Stop, Tools};
pub use safety::{MAX_RICH_BYTES, check_svg};
pub use scene::{MAX_POINTS, MAX_SHAPES, MAX_SVG_BYTES, Pt, Rgb, Scene, Shape, SubPath};
pub use svg::{SvgError, parse_svg};
