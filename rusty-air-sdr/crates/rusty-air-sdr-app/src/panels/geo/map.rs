// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `geo_map`: the map with tiles, tracks and stations.

use super::*;
use crate::widgets::tile_map;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub(super) struct MapSettings {
    lat: f64,
    lon: f64,
    zoom: f64,
    /// Download missing tiles from OpenStreetMap. On by default (as in the
    /// C++ app); shared by every map of the window.
    pub(super) download: bool,
    cap_mb: u64,
    pub(super) show_tracks: bool,
    pub(super) show_loose: bool,
    pub(super) show_sats: bool,
    pub(super) show_airports: bool,
    pub(super) show_labels: bool,
    /// Tracks not heard for this long are removed, minutes.
    max_age_min: f64,
    pub(super) follow_station: bool,
    /// The layers of sources that the map does not draw (`Layer::key`).
    pub(super) hidden_layers: Vec<String>,
}

impl MapSettings {
    /// True when the map draws the positions of this mode.
    pub(super) fn shows(&self, mode: &str) -> bool {
        self.hidden_layers.is_empty() || !self.hidden_layers.iter().any(|k| k == layer_of(mode).key())
    }
}

impl Default for MapSettings {
    fn default() -> Self {
        let v = MapView::default();
        MapSettings {
            lat: v.lat,
            lon: v.lon,
            zoom: v.zoom,
            download: tile_map::DEFAULT_DOWNLOAD,
            cap_mb: rusty_air_sdr_geo::tiles::DEFAULT_CAP_BYTES / (1024 * 1024),
            show_tracks: true,
            show_loose: true,
            show_sats: true,
            show_airports: true,
            show_labels: true,
            max_age_min: 60.0,
            follow_station: false,
            hidden_layers: Vec::new(),
        }
    }
}

pub(super) struct MapPanel {
    pub(super) sh: SharedRc,
    pub(super) s: MapSettings,
    pub(super) view: MapView,
    last_purge: Option<Instant>,
    pub(super) selected: Option<String>,
    show_settings: bool,
    /// A satellite was clicked: open the Satellite passes window.
    pub(super) open_passes: bool,
}

impl MapPanel {
    pub(super) fn new(sh: SharedRc) -> Self {
        MapPanel {
            sh,
            s: MapSettings::default(),
            view: MapView::default(),
            last_purge: None,
            selected: None,
            show_settings: false,
            open_passes: false,
        }
    }

    pub(super) fn settings_ui(&mut self, ui: &mut Ui) {
        let mut dl = self.s.download;
        if ui
            .checkbox(&mut dl, "Download missing tiles from OpenStreetMap")
            .on_hover_text("On by default. When on, the app asks tile.openstreetmap.org for the tiles that are not in the cache (OSM tile usage policy: no bulk downloads). The same switch serves every map of the window.")
            .changed()
        {
            self.s.download = dl;
            tile_map::with(|t| t.set_download(dl));
        }
        ui.horizontal(|ui| {
            ui.label("Cache size limit");
            if ui
                .add(
                    egui::DragValue::new(&mut self.s.cap_mb)
                        .range(10..=20_000)
                        .suffix(" MB"),
                )
                .changed()
            {
                let mb = self.s.cap_mb;
                tile_map::with(|t| t.set_cap_mb(mb));
            }
        });
        ui.label(format!("Cache: {}", default_cache_root().display()));
        ui.horizontal(|ui| {
            ui.label("Remove tracks after");
            ui.add(
                egui::DragValue::new(&mut self.s.max_age_min)
                    .range(1.0..=1440.0)
                    .suffix(" min"),
            );
        });
        let (stats, err) = tile_map::with(|t| (t.stats(), t.last_error.clone()));
        if let Some([cache, down, failed, dropped]) = stats {
            ui.label(format!("Tiles: {cache} from the cache, {down} downloaded, {failed} failed, {dropped} dropped"));
        }
        if let Some(e) = err {
            ui.colored_label(
                Color32::from_rgb(180, 60, 0),
                format!("Last tile error: {e}"),
            );
        }
        ui.label("Map data \u{a9} OpenStreetMap contributors, ODbL. Tiles: openstreetmap.org.");
    }
}

pub(super) use crate::widgets::tile_map::nice_length;

pub(super) fn mode_colour(mode: &str) -> Color32 {
    let h = mode.bytes().fold(2166136261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    });
    let hue = (h % 360) as f32 / 360.0;
    egui::ecolor::Hsva::new(hue, 0.85, 0.75, 1.0).into()
}

/// A polyline in positions; a segment that jumps more than half the screen
/// round the world (the date line) is not drawn.
pub(super) fn draw_polyline(
    painter: &egui::Painter,
    v: &MapView,
    c: Pos2,
    pts: &[(f64, f64)],
    stroke: Stroke,
) {
    let mut run: Vec<Pos2> = Vec::new();
    let mut prev_lon: Option<f64> = None;
    let flush = |run: &mut Vec<Pos2>| {
        if run.len() > 1 {
            painter.add(egui::Shape::line(std::mem::take(run), stroke));
        }
        run.clear();
    };
    for &(la, lo) in pts {
        if prev_lon.is_some_and(|p| (p - lo).abs() > 180.0) {
            flush(&mut run);
        }
        let (x, y) = v.to_screen(la, lo);
        if x.abs() > 1e5 || y.abs() > 1e5 {
            flush(&mut run);
        } else {
            run.push(c + Vec2::new(x as f32, y as f32));
        }
        prev_lon = Some(lo);
    }
    flush(&mut run);
}

impl Panel for MapPanel {
    fn id(&self) -> &'static str {
        "geo_map"
    }
    fn title(&self) -> &str {
        "Map"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Map
    }
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        let mut sh = self.sh.borrow_mut();
        for d in cx.new_decodes {
            sh.tracks.feed(d);
        }
        if self.last_purge.is_none_or(|t| t.elapsed().as_secs() >= 10) {
            self.last_purge = Some(Instant::now());
            sh.tracks.purge(now_unix(), self.s.max_age_min * 60.0);
        }
        if let Some((la, lo)) = sh.goto.take() {
            self.view.lat = la;
            self.view.lon = lo;
            self.view.zoom = self.view.zoom.max(8.0);
            self.s.follow_station = false;
        }
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        // the switch is shared with the other maps (the Aircraft tab): show its state
        self.s.download = tile_map::with(|t| t.download());
        // a window that is too narrow made the row wrap letter by letter
        // (the phone is narrower than that: the row wraps at its edge)
        if crate::widgets::sheet::area(ui.ctx()).is_none() {
            ui.set_min_width(520.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.s.show_tracks, "Tracks");
            ui.checkbox(&mut self.s.show_loose, "Other positions");
            ui.checkbox(&mut self.s.show_sats, "Satellites");
            ui.checkbox(&mut self.s.show_airports, "Airports");
            ui.checkbox(&mut self.s.show_labels, "Labels");
            self.sources_menu(ui);
            ui.add_enabled(cx.station.position.is_some(), egui::Checkbox::new(&mut self.s.follow_station, "Follow station"))
                .on_disabled_hover_text("Set your position first (Settings > Station)");
            let any = { let sh = self.sh.borrow(); !sh.tracks.is_empty() || !sh.tracks.loose.is_empty() };
            if crate::widgets::act_button(ui, "Clear tracks", any, "No tracks yet").clicked() {
                self.sh.borrow_mut().tracks.clear();
                self.selected = None;
            }
            ui.toggle_value(&mut self.show_settings, "Settings");
        });
        if self.show_settings {
            ui.group(|ui| self.settings_ui(ui));
        }
        {
            let sh = self.sh.borrow();
            let sel = self.selected.as_ref().and_then(|k| sh.tracks.get(k));
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{} tracks, {} other positions",
                    sh.tracks.len(),
                    sh.tracks.loose.len()
                ));
                if let Some(t) = sel {
                    ui.separator();
                    ui.strong(&t.label);
                    ui.label(&t.summary);
                }
            });
        }
        self.draw_map(ui, cx);
        if std::mem::take(&mut self.open_passes) {
            cx.open_panel("geo_passes");
        }
        self.s.lat = self.view.lat;
        self.s.lon = self.view.lon;
        self.s.zoom = self.view.zoom;
    }
    fn save(&self) -> Option<String> {
        serde_json::to_string(&self.s).ok()
    }
    fn load(&mut self, saved: &str) {
        if let Ok(s) = serde_json::from_str::<MapSettings>(saved) {
            self.s = s;
            let (dl, mb) = (self.s.download, self.s.cap_mb);
            tile_map::with(|t| {
                t.set_download(dl);
                t.set_cap_mb(mb);
            });
            self.view = MapView {
                lat: if self.s.lat.is_finite() {
                    self.s.lat.clamp(-85.0, 85.0)
                } else {
                    0.0
                },
                lon: if self.s.lon.is_finite() {
                    rusty_air_sdr_geo::locator::wrap180(self.s.lon)
                } else {
                    0.0
                },
                zoom: if self.s.zoom.is_finite() {
                    self.s.zoom.clamp(1.0, 19.0)
                } else {
                    2.0
                },
            };
        }
    }
}
