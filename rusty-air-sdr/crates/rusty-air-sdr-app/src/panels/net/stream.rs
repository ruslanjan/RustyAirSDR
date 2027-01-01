// SPDX-License-Identifier: GPL-3.0-or-later

//! Listen-only sharing. The port is the only saved setting.
use super::*;
use rusty_air_sdr_remote::{audio_stream::{AudioStream, generate_password, valid_password}, bridge::AudioHub};

pub(super) struct ListenPanel {
    hub: Arc<AudioHub>,
    stream: Option<AudioStream>,
    port: u16,
    password: String,
    note: String,
}

impl ListenPanel {
    pub(super) fn new(hub: Arc<AudioHub>) -> Self {
        Self { hub, stream: None, port: 8877, password: String::new(), note: String::new() }
    }

    fn start(&mut self) {
        match AudioStream::start(self.hub.clone(), self.port, &self.password) {
            Ok(server) => {
                self.stream = Some(server);
                self.note.clear();
            }
            Err(e) => self.note = e.to_string(),
        }
    }

    fn controls(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let on = self.stream.is_some();
        ui.heading(if on { "Sharing receiver audio" } else { "Share receiver audio" });
        ui.label("Listeners hear this receiver only. They cannot tune the radio.");
        ui.add_space(6.0);
        ui.add_enabled_ui(!on, |ui| {
            ui.horizontal(|ui| port_edit(ui, "Local port", &mut self.port));
            let label = ui.label("Stream password");
            if ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(f32::INFINITY))
                .labelled_by(label.id).changed()
            {
                self.note.clear();
            }
        });
        ui.horizontal_wrapped(|ui| {
            if !on && ui.button("Generate password").clicked() {
                match generate_password() {
                    Ok(password) => {
                        self.password = password;
                        self.note = "Password generated.".into();
                    }
                    Err(e) => self.note = e,
                }
            }
            if !self.password.is_empty() && ui.button("Copy password").clicked() {
                ui.ctx().copy_text(self.password.clone());
                self.note = "Password copied.".into();
            }
        });
        if !on {
            ui.weak("Use at least 12 characters. The password is not saved.");
        }
        ui.add_space(5.0);
        let mut mute = cx.muted;
        if ui.checkbox(&mut mute, "Mute this device only").changed() {
            cx.send(Command::SetMute(mute));
        }
        ui.weak("The stream stays audible when this device is muted.");
        ui.separator();
        if let Some(server) = &self.stream {
            let url = format!("http://127.0.0.1:{}", server.port());
            ui.label(format!("{} listening", server.listeners()));
            if !cx.snapshot.running {
                ui.label("Start reception to send audio.");
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open player").clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                }
                if ui.button("Stop sharing").clicked() {
                    self.stop_all();
                }
            });
            ui.monospace(&url);
            ui.separator();
            ui.strong("Cloudflare Tunnel");
            ui.label("Run this command in a terminal on this computer. Share the HTTPS link it prints and send the password separately.");
            let command = format!("cloudflared tunnel --url {url}");
            ui.add(egui::Label::new(egui::RichText::new(&command).monospace()).wrap());
            if ui.button("Copy tunnel command").clicked() {
                ui.ctx().copy_text(command);
                self.note = "Tunnel command copied.".into();
            }
        } else {
            if ui.button("Start sharing").clicked() {
                if valid_password(&self.password) {
                    self.start();
                } else {
                    self.note = "Enter at least 12 characters or select Generate password.".into();
                }
            }
            ui.label("Starts a local player. Use Cloudflare Tunnel to share it over the internet.");
        }
        if !self.note.is_empty() {
            ui.strong(&self.note);
        }
    }
}

impl Panel for ListenPanel {
    fn id(&self) -> &'static str { "net_audio" }
    fn title(&self) -> &str { "Audio stream" }
    fn group(&self) -> PanelGroup { PanelGroup::Network }
    fn window_size(&self) -> [f32; 2] { [410.0, 452.0] }
    fn audio_listeners(&self) -> Option<usize> { self.stream.as_ref().map(AudioStream::listeners) }
    fn stop_all(&mut self) {
        self.stream = None;
        self.note = "Sharing stopped.".into();
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        crate::widgets::sheet::phone(ui);
        egui::ScrollArea::vertical().show(ui, |ui| self.controls(ui, cx));
    }
    fn save(&self) -> Option<String> { Some(self.port.to_string()) }
    fn load(&mut self, saved: &str) {
        if let Ok(port @ 1..=65535) = saved.parse::<u16>() { self.port = port; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_and_its_password_do_not_survive_a_restart() {
        let mut p = ListenPanel::new(Arc::default());
        p.password = generate_password().unwrap();
        p.port = 0;
        p.start();
        assert_eq!(p.audio_listeners(), Some(0));
        p.port = p.stream.as_ref().unwrap().port();
        let saved = p.save().unwrap();
        assert!(!saved.contains(&p.password));
        let mut next = ListenPanel::new(Arc::default());
        next.load(&saved);
        assert_eq!(next.port, p.port);
        assert!(next.stream.is_none() && next.password.is_empty());
        p.stop_all();
        assert_eq!(p.audio_listeners(), None);
    }
}
