//! Turkish chosen (K136; docs/mimari/paneller.md "8."): the panels, the line over the scene and the core thread's
//! lines speak it, the panels' other choices stay as they were, and the panels' file keeps it. A binary of its own: the
//! language is the process's, and every other test speaks English.

mod common;

use common::{glb_dir, settle};
use tetra_viewer::draw::Fill;
use tetra_viewer::lang::Lang;
use tetra_viewer::panels::{Panels, Shown};
use tetra_viewer::settings::Settings;
use tetra_viewer::worker::{Command, Status, Worker};

fn shown<'a>(status: &'a Status, names: &'a [String]) -> Shown<'a> {
    Shown {
        status,
        names,
        numbers: &[],
        curves: None,
        idle: true,
        free_look: [0.0, 0.0, -1.0],
        through_aspect: 1.5,
        ai_camera: None,
        ai_scene: false,
        ai_peek: None,
        ai_refuses: None,
        compared: None,
        rotation: None,
        frame_ms: 0.0,
        viewed: false,
        pixels: [1280, 800],
    }
}

/// The texts a frame of the panels painted.
fn painted(panels: &mut Panels, status: &Status) -> Vec<String> {
    fn texts(shapes: impl IntoIterator<Item = egui::Shape>, all: &mut Vec<String>) {
        for shape in shapes {
            match shape {
                egui::Shape::Text(text) => all.push(text.galley.text().to_string()),
                egui::Shape::Vec(inner) => texts(inner, all),
                _ => {}
            }
        }
    }
    let ctx = egui::Context::default();
    let names: Vec<String> = Vec::new();
    let window = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 6000.0))), ..egui::RawInput::default() };
    let (mut commands, mut actions, mut all) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..2 {
        let mut output = ctx.run_ui(window.clone(), |ui| panels.show(ui, &shown(status, &names), &mut commands, &mut actions));
        output.textures_delta.clear();
        all.clear();
        texts(output.shapes.into_iter().map(|clipped| clipped.shape), &mut all);
    }
    all
}

#[test]
fn turkish_chosen_is_spoken_by_the_panels_and_the_core_thread() {
    assert_eq!(Lang::now(), Lang::En, "English unless chosen");
    let mut panels = Panels::new(false);
    panels.show_group("tools");
    let status = Status::default();
    let english = painted(&mut panels, &status);
    assert!(english.iter().any(|t| t == "Interface") && english.iter().any(|t| t == "English"), "{english:?}");
    assert_eq!(panels.hud_line(&shown(&status, &[])), "– fps · vertex eye 0 · free camera");
    // The panels' file chooses Turkish: the panels keep every other choice, and their file keeps the language.
    let kept = panels.settings();
    let turkish = Settings::read("language = tr\n", kept.clone());
    assert_eq!(turkish, Settings { language: Lang::Tr, ..kept.clone() });
    panels.apply(&turkish);
    assert_eq!(Lang::now(), Lang::Tr);
    assert_eq!(panels.settings(), turkish, "applying the language changes nothing else");
    assert_eq!(Settings::read(&turkish.text(), kept.clone()).language, Lang::Tr);
    let drawn = painted(&mut panels, &status);
    assert!(drawn.iter().any(|t| t == "Arayüz") && drawn.iter().any(|t| t == "Türkçe") && !drawn.iter().any(|t| t == "Interface"), "{drawn:?}");
    assert_eq!(panels.hud_line(&shown(&status, &[])), "– kare/s · köşe gözü 0 · serbest kamera");
    assert_eq!(panels.settings(), turkish, "drawn, the panels keep their choices");
    // The core thread's lines follow the language as it is when they are written.
    let mut worker = Worker::spawn(Fill { model: true, ..Fill::ALL });
    worker.send(Command::Meshless(true));
    worker.send(Command::OpenGlb(glb_dir().join("../parcalar/yapraklar.glb")));
    let opened = settle(&worker);
    let s = &opened.status;
    assert!(s.glb.starts_with("yapraklar.glb: 1 düğüm, 96 nesne, 96 kabul, 0 ret; yönü çevrilen 4; açılış ") && s.glb.ends_with(" ms; tet ağı kurulmadı"), "{}", s.glb);
    assert!(opened.log[0].text.starts_with("yapraklar.glb açıldı, tet ağı kurulmadı: "), "{:?}", opened.log);
    assert_eq!(s.audit_line, "Denetim koşulmadı.");
    // Back to English: the next line is English.
    Lang::En.set();
    worker.send(Command::BuildMesh);
    let built = settle(&worker);
    assert!(built.log.iter().any(|e| e.text.starts_with("yapraklar.glb loaded: 1 node, 96 objects, ")), "{:?}", built.log);
    assert_eq!(painted(&mut panels, &status).iter().filter(|t| *t == "Interface").count(), 1);
}
