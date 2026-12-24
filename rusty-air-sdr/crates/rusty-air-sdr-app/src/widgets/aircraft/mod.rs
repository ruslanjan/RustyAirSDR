// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Aircraft tab of the aviation modes, as the C++ app's: the aircraft
//! heard on every aviation mode in one table (address, callsign,
//! registration, altitude, speed, track, squawk, position, distance) and a
//! map beside it with each aircraft turned to its track, a label with its
//! callsign, altitude, speed and squawk, its trail, where it should be now
//! between two positions, and range rings round the station. A picked
//! aircraft shows all that is known of it, with its last messages (ACARS
//! and the like).

mod map;
mod phone;
pub mod store;
mod table;
#[cfg(test)]
mod tests;

use egui::{Color32, Ui};
use rusty_air_sdr_core::Decode;
use rusty_air_sdr_geo::locator::great_circle;
use rusty_air_sdr_geo::view::MapView;
use serde::{Deserialize, Serialize};
use std::time::{Instant, SystemTime};
pub use store::{Aircraft, AircraftStore, is_aviation};

/// What the tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AcView {
    #[default]
    MapAndTable,
    Map,
    Table,
}

/// The units of altitude, speed and distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Units {
    /// Metres, km/h, km.
    #[default]
    Metric,
    /// Feet, knots, nautical miles.
    Aviation,
    /// Feet, mph, statute miles.
    Imperial,
}

impl Units {
    pub const ALL: [Units; 3] = [Units::Metric, Units::Aviation, Units::Imperial];
    pub fn name(self) -> &'static str {
        match self {
            Units::Metric => "Metric (m, km/h, km)",
            Units::Aviation => "Aviation (ft, kt, nm)",
            Units::Imperial => "Imperial (ft, mph, mi)",
        }
    }
    pub fn alt(self, ft: f64) -> String {
        match self {
            Units::Metric => format!("{:.0} m", ft * 0.3048),
            _ => format!("{ft:.0} ft"),
        }
    }
    pub fn speed(self, kt: f64) -> String {
        match self {
            Units::Metric => format!("{:.0} km/h", kt * 1.852),
            Units::Aviation => format!("{kt:.0} kt"),
            Units::Imperial => format!("{:.0} mph", kt * 1.150_78),
        }
    }
    pub fn dist(self, km: f64) -> String {
        match self {
            Units::Metric => format!("{km:.1} km"),
            Units::Aviation => format!("{:.1} nm", km / 1.852),
            Units::Imperial => format!("{:.1} mi", km / 1.609_344),
        }
    }
    pub fn vrate(self, fpm: f64) -> String {
        match self {
            Units::Metric => format!("{:+.1} m/s", fpm * 0.00508),
            _ => format!("{fpm:+.0} ft/min"),
        }
    }
    /// One unit of distance on the map, km (for the range rings).
    pub fn dist_unit_km(self) -> f64 {
        match self {
            Units::Metric => 1.0,
            Units::Aviation => 1.852,
            Units::Imperial => 1.609_344,
        }
    }
    pub fn dist_unit(self) -> &'static str {
        match self {
            Units::Metric => "km",
            Units::Aviation => "nm",
            Units::Imperial => "mi",
        }
    }
}

/// What the label beside each aircraft says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Labels {
    /// Callsign, altitude and speed, squawk.
    #[default]
    Full,
    /// The callsign only.
    Name,
    Off,
}

/// The saved settings of the tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AircraftSettings {
    pub view: AcView,
    pub units: Units,
    pub labels: Labels,
    pub trails: bool,
    /// Draw each aircraft where it should be now (from its last position,
    /// speed and track), up to a minute after its last position.
    pub predict: bool,
    pub rings: bool,
    /// Aircraft not heard for this long leave the list, minutes.
    pub max_age_min: f64,
    /// The map's centre and zoom when last shown: latitude, longitude, zoom.
    pub map: Option<[f64; 3]>,
}

impl Default for AircraftSettings {
    fn default() -> Self {
        AircraftSettings {
            view: AcView::default(),
            units: Units::default(),
            labels: Labels::default(),
            trails: true,
            predict: true,
            rings: true,
            max_age_min: 5.0,
            map: None,
        }
    }
}

/// Seconds after its last position that an aircraft is still drawn where
/// it should be by now.
pub const PREDICT_MAX_S: f64 = 60.0;

/// The columns of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    /// Callsign, else registration, else address (the phone's one column).
    Name,
    Icao,
    Callsign,
    Reg,
    Alt,
    Speed,
    Track,
    VRate,
    Squawk,
    Lat,
    Lon,
    Dist,
    Msgs,
    Seen,
    Modes,
}

impl Col {
    pub(crate) const ALL: [Col; 14] = [
        Col::Icao,
        Col::Callsign,
        Col::Reg,
        Col::Alt,
        Col::Speed,
        Col::Track,
        Col::VRate,
        Col::Squawk,
        Col::Lat,
        Col::Lon,
        Col::Dist,
        Col::Msgs,
        Col::Seen,
        Col::Modes,
    ];
    pub(crate) fn title(self) -> &'static str {
        match self {
            Col::Name => "Aircraft",
            Col::Icao => "ICAO",
            Col::Callsign => "Callsign",
            Col::Reg => "Reg",
            Col::Alt => "Alt",
            Col::Speed => "Speed",
            Col::Track => "Trk",
            Col::VRate => "V/S",
            Col::Squawk => "Sqk",
            Col::Lat => "Lat",
            Col::Lon => "Lon",
            Col::Dist => "Dist",
            Col::Msgs => "Msgs",
            Col::Seen => "Seen",
            Col::Modes => "Heard on",
        }
    }
    pub(crate) fn width(self) -> f32 {
        match self {
            Col::Icao | Col::Reg | Col::Alt | Col::Lat | Col::Dist => 62.0,
            Col::Name | Col::Callsign | Col::Speed | Col::Lon | Col::VRate => 72.0,
            Col::Track | Col::Squawk | Col::Msgs | Col::Seen => 42.0,
            Col::Modes => 120.0,
        }
    }
}

/// The Aircraft tab.
pub struct AircraftPanel {
    pub store: AircraftStore,
    pub(crate) view: MapView,
    view_ready: bool,
    pub selected: Option<String>,
    filter: String,
    sort: (Col, bool),
    last_purge: Option<Instant>,
    /// The tab is shown in its own window.
    pub popped: bool,
    /// The user asked to set the station (its window opens).
    pub want_station: bool,
    /// Centre the map on the picked aircraft at the next frame.
    center_on_pick: bool,
    /// The phone layout: one view at a time, the options folded away.
    pub phone: bool,
    phone_view: AcView,
    phone_options: bool,
}

impl Default for AircraftPanel {
    fn default() -> Self {
        AircraftPanel {
            store: AircraftStore::default(),
            view: MapView { zoom: 7.0, ..MapView::default() },
            view_ready: false,
            selected: None,
            filter: String::new(),
            sort: (Col::Seen, false),
            last_purge: None,
            popped: false,
            want_station: false,
            center_on_pick: false,
            phone: false,
            phone_view: AcView::Map,
            phone_options: false,
        }
    }
}

pub(crate) fn now_unix() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn age_text(s: f64) -> String {
    let s = s.max(0.0);
    if s < 60.0 {
        format!("{s:.0} s")
    } else if s < 3600.0 {
        format!("{:.0} min", s / 60.0)
    } else {
        format!("{:.1} h", s / 3600.0)
    }
}

impl AircraftPanel {
    /// Take the decodes of a frame.
    pub fn feed(&mut self, decodes: &[Decode]) {
        self.store.feed(decodes);
    }

    /// The aircraft that pass the filter, sorted as the table is.
    fn rows(&self, station: Option<(f64, f64)>, now: f64) -> Vec<&Aircraft> {
        let f = self.filter.trim().to_ascii_uppercase();
        let mut v: Vec<&Aircraft> = self
            .store
            .iter()
            .filter(|a| {
                f.is_empty()
                    || [a.icao.as_deref(), a.callsign.as_deref(), a.registration.as_deref(), a.squawk.as_deref()]
                        .into_iter()
                        .flatten()
                        .any(|s| s.contains(&f))
            })
            .collect();
        let dist = |a: &Aircraft| match (station, a.last_fix()) {
            (Some((sla, slo)), Some(p)) => great_circle(sla, slo, p.lat, p.lon).0,
            _ => f64::INFINITY,
        };
        let (col, asc) = self.sort;
        let key_num = |a: &Aircraft| -> f64 {
            match col {
                Col::Alt => a.alt_ft.unwrap_or(f64::NEG_INFINITY),
                Col::Speed => a.speed_kt.unwrap_or(f64::NEG_INFINITY),
                Col::Track => a.track_deg.unwrap_or(f64::NEG_INFINITY),
                Col::VRate => a.vrate_fpm.unwrap_or(f64::NEG_INFINITY),
                Col::Lat => a.last_fix().map_or(f64::NEG_INFINITY, |p| p.lat),
                Col::Lon => a.last_fix().map_or(f64::NEG_INFINITY, |p| p.lon),
                Col::Dist => dist(a),
                Col::Msgs => a.count as f64,
                Col::Seen => now - a.last_seen,
                _ => 0.0,
            }
        };
        let key_text = |a: &Aircraft| -> String {
            match col {
                Col::Name => a.name().to_owned(),
                Col::Icao => a.icao.clone().unwrap_or_default(),
                Col::Callsign => a.callsign.clone().unwrap_or_default(),
                Col::Reg => a.registration.clone().unwrap_or_default(),
                Col::Squawk => a.squawk.clone().unwrap_or_default(),
                Col::Modes => a.modes.join(" "),
                _ => String::new(),
            }
        };
        let numeric = !matches!(col, Col::Name | Col::Icao | Col::Callsign | Col::Reg | Col::Squawk | Col::Modes);
        v.sort_by(|a, b| {
            let o = if numeric {
                key_num(a).total_cmp(&key_num(b))
            } else {
                // empty cells last whatever the direction
                let (x, y) = (key_text(a), key_text(b));
                match (x.is_empty(), y.is_empty()) {
                    (true, false) => return std::cmp::Ordering::Greater,
                    (false, true) => return std::cmp::Ordering::Less,
                    _ => x.cmp(&y),
                }
            };
            let o = if asc { o } else { o.reverse() };
            o.then_with(|| a.key.cmp(&b.key))
        });
        v
    }

    /// The whole tab.
    pub fn ui(&mut self, ui: &mut Ui, s: &mut AircraftSettings, station: Option<(f64, f64)>, popped_out: bool, empty: &crate::widgets::empty::Empty) {
        let now = now_unix();
        if self.last_purge.is_none_or(|t| t.elapsed().as_secs() >= 5) {
            self.last_purge = Some(Instant::now());
            self.store.purge(now, s.max_age_min * 60.0);
            if self.selected.as_ref().is_some_and(|k| self.store.get(k).is_none()) {
                self.selected = None;
            }
        }
        if !self.view_ready {
            self.view_ready = true;
            if let Some([la, lo, z]) = s.map.filter(|m| m.iter().all(|x| x.is_finite())) {
                self.view = MapView { lat: la.clamp(-85.0, 85.0), lon: rusty_air_sdr_geo::locator::wrap180(lo), zoom: z.clamp(1.0, 19.0) };
            } else if let Some((la, lo)) = station {
                self.view = MapView { lat: la, lon: lo, zoom: 7.0 };
            } else {
                // no station and nothing saved: the first aircraft with a position
                self.view_ready = false;
                if let Some(p) = self.store.iter().find_map(|a| a.last_fix()) {
                    self.view = MapView { lat: p.lat, lon: p.lon, zoom: 7.0 };
                    self.view_ready = true;
                }
            }
        }
        if self.phone && !popped_out {
            self.phone_ui(ui, s, station, now, empty);
            return;
        }
        self.toolbar(ui, s, station, popped_out);
        if self.popped && !popped_out {
            ui.add_space(8.0);
            ui.label("The aircraft are in their own window.");
            if ui.button("Put them back here").clicked() {
                self.popped = false;
            }
            return;
        }
        if self.store.is_empty() {
            empty.show(ui);
        }
        self.detail(ui, s, station, now);
        let avail = ui.available_size();
        match s.view {
            AcView::Map => self.map_ui(ui, s, station, avail),
            AcView::Table => self.table(ui, s, station, now, &Col::ALL),
            AcView::MapAndTable => {
                // the table keeps its header and some rows
                let h = (avail.y * 0.58).min(avail.y - 110.0).max(100.0);
                self.map_ui(ui, s, station, egui::vec2(avail.x, h));
                ui.add_space(4.0);
                self.table(ui, s, station, now, &Col::ALL);
            }
        }
        self.save_view(s);
    }

    /// Keep the map's centre and zoom in the settings.
    fn save_view(&self, s: &mut AircraftSettings) {
        if self.view_ready {
            let m = [self.view.lat, self.view.lon, self.view.zoom];
            if s.map != Some(m) {
                s.map = Some(m);
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, s: &mut AircraftSettings, station: Option<(f64, f64)>, popped_out: bool) {
        ui.horizontal_wrapped(|ui| {
            for (v, name, tip) in [
                (AcView::MapAndTable, "Map + table", "The map with the table under it"),
                (AcView::Map, "Map", "Only the map"),
                (AcView::Table, "Table", "Only the table"),
            ] {
                ui.selectable_value(&mut s.view, v, name).on_hover_text(tip);
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Search callsign, hex, reg, squawk").desired_width(170.0));
            if !self.filter.is_empty() && ui.small_button("✕").on_hover_text("Clear the search").clicked() {
                self.filter.clear();
            }
            if !popped_out
                && ui.button(if self.popped { "Put back" } else { "Own window" }).on_hover_text("Show the aircraft in a window of their own, as large as you like").clicked()
            {
                self.popped = !self.popped;
            }
        });
        self.options_row(ui, s, station);
        self.count_row(ui, station);
    }

    /// Units, labels, trails, prediction, rings, online map, how long to keep, Clear.
    fn options_row(&mut self, ui: &mut Ui, s: &mut AircraftSettings, station: Option<(f64, f64)>) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("ac_units").selected_text(s.units.name()).show_ui(ui, |ui| {
                for u in Units::ALL {
                    ui.selectable_value(&mut s.units, u, u.name());
                }
            });
            egui::ComboBox::from_id_salt("ac_labels")
                .selected_text(match s.labels {
                    Labels::Full => "Labels: full",
                    Labels::Name => "Labels: callsign",
                    Labels::Off => "Labels: off",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.labels, Labels::Full, "Callsign, altitude, speed, squawk");
                    ui.selectable_value(&mut s.labels, Labels::Name, "Callsign only");
                    ui.selectable_value(&mut s.labels, Labels::Off, "No labels");
                });
            ui.checkbox(&mut s.trails, "Trails");
            ui.checkbox(&mut s.predict, "Predict positions")
                .on_hover_text("Draw each aircraft where it should be by now, from its last position, speed and track (up to a minute after the last position). The dashed line goes back to the position heard.");
            ui.add_enabled(station.is_some(), egui::Checkbox::new(&mut s.rings, "Range rings"))
                .on_disabled_hover_text("Set your position first (Settings > Station)");
            let mut dl = crate::widgets::tile_map::with(|t| t.download());
            if ui
                .checkbox(&mut dl, "Online map")
                .on_hover_text("Download the map tiles that are not in the cache from OpenStreetMap. Off: only the tiles already in the cache are drawn. The same switch serves every map.")
                .changed()
            {
                crate::widgets::tile_map::with(|t| t.set_download(dl));
            }
            ui.label("Keep");
            ui.add(egui::DragValue::new(&mut s.max_age_min).range(1.0..=120.0).speed(0.2).suffix(" min"))
                .on_hover_text("Aircraft not heard for this long leave the list and the map");
            if crate::widgets::act_button(ui, "Clear", !self.store.is_empty(), crate::widgets::NOTHING_YET).clicked() {
                self.store.clear();
                self.selected = None;
            }
        });
    }

    /// The count of aircraft, the emergencies, "Set your position".
    fn count_row(&mut self, ui: &mut Ui, station: Option<(f64, f64)>) {
        let with_pos = self.store.iter().filter(|a| !a.trail.is_empty()).count();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} aircraft, {with_pos} with a position", self.store.len()));
            let emergencies: Vec<String> =
                self.store.iter().filter_map(|a| a.emergency().map(|e| format!("{} {} ({e})", a.name(), a.squawk.as_deref().unwrap_or("")))).collect();
            if !emergencies.is_empty() {
                ui.colored_label(Color32::from_rgb(230, 50, 50), format!("Squawking: {}", emergencies.join(", ")));
            }
            if station.is_none() && ui.small_button("Set your position").on_hover_text("For distances and range rings (Settings > Station)").clicked() {
                self.want_station = true;
            }
        });
    }
}
