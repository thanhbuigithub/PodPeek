use std::error::Error;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::time::{Duration, SystemTime};

use windows_numerics::Matrix3x2;

use crate::app::strings;
use crate::modes::Mode;
use crate::pods::{Charge, PodKind, Reading};
use crate::settings::Language;
use crate::ui::canvas::{Canvas, Color, Graphics, Paint, Rect, Shape, Surface};
use crate::ui::card::{self, HeadsetRow, Layout, Listening, Motion, Page, Pointer, Status, View};
use crate::ui::popup::{draw_card, Shadow};
use crate::ui::theme::{Palette, DARK, LIGHT};

const SCALE: f32 = 2.0;
/// Numbers of the scenes on the overview picture.
const OVERVIEW: [[usize; 3]; 2] = [[9, 2, 3], [4, 5, 6]];

struct Scene {
    file: &'static str,
    palette: &'static Palette,
    title: &'static str,
    status: Status,
    charge: Option<Charge<Option<Reading>>>,
    page: Page,
    listening: Listening,
}

/// `--render [folder]`: PNG screenshots of every state of the card, in `en` and `vi`.
pub fn run(folder: &Path) -> Result<(), Box<dyn Error>> {
    let now = SystemTime::now();
    let graphics = Graphics::new()?;
    let scenes = scenes(now);
    for (language, name, speaker) in
        [(Language::English, "en", "Living Room Speaker"), (Language::Vietnamese, "vi", "Loa phòng khách")]
    {
        let folder = folder.join(name);
        fs::create_dir_all(&folder)?;
        let views: Vec<View> = scenes.iter().map(|scene| scene.view(language, speaker, now)).collect();

        for (scene, view) in scenes.iter().zip(&views) {
            let height = layout(&graphics, view).height;
            let file = folder.join(scene.file).with_extension("png");
            save(&graphics, &file, card::WIDTH, height, SCALE, |c| paint_scene(c, view, &layout(&graphics, view)))?;
        }

        let rows = OVERVIEW.map(|row| row.map(|scene| (&views[scene - 1], layout(&graphics, &views[scene - 1]))));
        let row_height = |row: &[(&View, Layout); 3]| row.iter().map(|(_, layout)| layout.height).fold(0.0, f32::max);
        let (width, height) = (3.0 * card::WIDTH, rows.iter().map(row_height).sum());
        save(&graphics, &folder.join("overview.png"), width, height, 1.0, |c| {
            c.fill(Shape::rounded(Rect::new(0.0, 0.0, width, height), 0.0), Color(0xFF0B0B10));
            let mut bottom = 0.0;
            for row in &rows {
                bottom += row_height(row);
                for (column, (view, layout)) in row.iter().enumerate() {
                    let at = Matrix3x2::translation(column as f32 * card::WIDTH, bottom - layout.height);
                    c.with(at, 1.0, |c| paint_scene(c, view, layout));
                }
            }
        })?;
    }
    Ok(())
}

fn scenes(now: SystemTime) -> Vec<Scene> {
    let reading = |percent, charging, minutes: u64| {
        Some(Reading { percent, charging, at: now - Duration::from_secs(60 * minutes) })
    };
    // Percentages and ages in minutes.
    let earbuds = |[left, right, case]: [u8; 3], charging, [buds_age, case_age]: [u64; 2]| {
        Some(Charge::Earbuds {
            left: reading(left, charging, buds_age),
            right: reading(right, charging, buds_age),
            case: reading(case, charging, case_age),
        })
    };
    let scene = |file, palette, title, status, charge| Scene {
        file,
        palette,
        title,
        status,
        charge,
        page: Page::Main,
        listening: Listening::Hidden,
    };
    let (pro, connected, disconnected) = ("AirPods Pro", Status::Connected, Status::Disconnected);
    let single = Some(Charge::Headphones(reading(60, false, 0)));
    vec![
        scene("1-dark-connected", &DARK, pro, connected, earbuds([80, 70, 50], false, [0, 0])),
        scene("2-dark-case-open", &DARK, pro, disconnected, earbuds([100, 90, 40], true, [0, 0])),
        scene("3-dark-not-paired", &DARK, "AirPods", Status::NotPaired, None),
        scene("4-light-low-battery", &LIGHT, pro, connected, earbuds([20, 10, 70], false, [0, 0])),
        Scene { page: Page::Options, ..scene("5-dark-options", &DARK, pro, connected, None) },
        scene("6-dark-headphones", &DARK, "AirPods Max", Status::Connecting, single),
        scene("7-dark-case-remembered", &DARK, pro, connected, earbuds([80, 70, 50], false, [0, 120])),
        scene("8-light-last-seen", &LIGHT, pro, disconnected, earbuds([80, 70, 50], false, [180, 180])),
        Scene {
            listening: Listening::Mode(Mode::NoiseCancelling),
            ..scene("9-dark-listening-modes", &DARK, pro, connected, earbuds([80, 70, 50], false, [0, 0]))
        },
        Scene {
            listening: Listening::Mode(Mode::Transparency),
            ..scene("10-light-listening-modes", &LIGHT, pro, connected, earbuds([80, 70, 50], false, [0, 0]))
        },
        Scene {
            listening: Listening::Waiting,
            ..scene("11-dark-listening-modes-waiting", &DARK, pro, connected, earbuds([80, 70, 50], false, [0, 0]))
        },
        Scene {
            listening: Listening::Failed,
            ..scene("12-light-listening-modes-failed", &LIGHT, pro, connected, earbuds([80, 70, 50], false, [0, 0]))
        },
    ]
}

impl Scene {
    fn view(&self, language: Language, speaker: &str, now: SystemTime) -> View {
        let row = |name: &str, selected| HeadsetRow { address: 0, name: name.into(), selected };
        View {
            page: self.page,
            palette: self.palette,
            strings: strings(language),
            title: self.title.into(),
            status: self.status,
            kind: match self.charge {
                Some(Charge::Headphones(_)) => PodKind::Headphones,
                _ => PodKind::Earbuds,
            },
            charge: self.charge,
            reports_battery: true,
            now,
            notice: None,
            switches: [true, false, true, false, false, false],
            modes: &Mode::ALL,
            listening: self.listening,
            language,
            headsets: vec![row("AirPods Pro", true), row(speaker, false)],
        }
    }
}

fn layout(graphics: &Graphics, view: &View) -> Layout {
    card::draw(&mut Canvas::measuring(graphics, SCALE), view, &Motion::at_rest(view), Pointer::default())
}

/// The card on something like a desktop wallpaper, so the shadow is visible.
fn paint_scene(c: &mut Canvas, view: &View, layout: &Layout) {
    let area = Rect::new(0.0, 0.0, card::WIDTH, layout.height);
    let (start, end) = if std::ptr::eq(view.palette, &DARK) {
        (Color(0xFF303655), Color(0xFF10121C))
    } else {
        (Color(0xFFC8D8F0), Color(0xFFF2E4EE))
    };
    let wallpaper = Paint::Linear { area, from: (0.0, 0.0), to: (0.5, 0.866), stops: &[(0.0, start), (1.0, end)] };
    c.fill(Shape::rounded(area, 0.0), wallpaper);
    draw_card(c, view, &Motion::at_rest(view), Pointer::default(), layout, &mut Shadow::default());
}

/// Draws an opaque picture and writes it as a PNG.
fn save(
    graphics: &Graphics,
    file: &Path,
    width: f32,
    height: f32,
    scale: f32,
    paint: impl FnOnce(&mut Canvas),
) -> Result<(), Box<dyn Error>> {
    let (width, height) = ((width * scale) as i32, (height * scale) as i32);
    let mut surface = Surface::new(graphics)?;
    surface.draw(graphics, width, height, scale, paint)?;
    let rgb: Vec<u8> = surface.pixels().chunks(4).flat_map(|bgra| [bgra[2], bgra[1], bgra[0]]).collect();

    let mut encoder = png::Encoder::new(BufWriter::new(File::create(file)?), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&rgb)?;
    Ok(())
}
