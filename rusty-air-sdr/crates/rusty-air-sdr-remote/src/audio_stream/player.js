// SPDX-License-Identifier: GPL-3.0-or-later
"use strict";
const el = id => document.getElementById(id);
const wave = el("wave"), ctx = wave.getContext("2d");
const form = el("login"), password = el("password"), volume = el("volume");
let session;

function statusLine(text, live = false) {
  el("status").textContent = text;
  el("status").classList.toggle("live", live);
}

function stop(message = "") {
  const s = session;
  session = null;
  if (s) {
    cancelAnimationFrame(s.frame);
    clearTimeout(s.timer);
    s.socket?.close();
    s.audio.close();
  }
  if (document.fullscreenElement) document.exitFullscreen();
  wave.classList.remove("large");
  el("player").hidden = true;
  form.hidden = false;
  el("play").disabled = false;
  el("error").textContent = message;
  statusLine("Locked");
}

function draw(s) {
  if (s !== session) return;
  const scale = Math.min(devicePixelRatio || 1, 2);
  const w = Math.round(wave.clientWidth * scale), h = Math.round(wave.clientHeight * scale);
  if (wave.width !== w || wave.height !== h) {
    wave.width = w;
    wave.height = h;
  }
  ctx.clearRect(0, 0, w, h);
  const { analyser, bins, levels } = s;
  analyser.getFloatFrequencyData(bins);
  // A log axis gives the low end broad, rounded lobes and the high end
  // narrow peaks. Draw both halves from the same live analyser data.
  const n = levels.length;
  const bin = s.audio.sampleRate / analyser.fftSize;
  const x = i => i * w / (n - 1);
  for (let i = 0; i < n; i++) {
    const f = Math.min(bins.length - 2, 35 * Math.pow(12000 / 35, i / (n - 1)) / bin);
    const k = Math.floor(f);
    const db = Math.max(-100, bins[k]) * (1 - (f-k)) + Math.max(-100, bins[k+1]) * (f-k);
    const v = Math.pow(Math.min(1, Math.max(0, (db + 78) / 63)), 1.8);
    levels[i] += (v - levels[i]) * (v > levels[i] ? 0.72 : 0.24);
  }
  ctx.fillStyle = "#fff";
  ctx.beginPath();
  for (const side of [-1, 1]) {
    const y = i => h * (0.5 + side * 0.46 * levels[i]);
    const start = side < 0 ? 0 : n - 1;
    ctx.lineTo(x(start), y(start));
    for (let i = start; i - side >= 0 && i - side < n; i -= side) {
      const j = i - side;
      ctx.quadraticCurveTo(x(i), y(i), (x(i)+x(j))/2, (y(i)+y(j))/2);
    }
    ctx.lineTo(x(n - 1 - start), y(n - 1 - start));
  }
  ctx.closePath();
  ctx.fill();
  if (s.last && performance.now() - s.last > 1300) {
    statusLine("Waiting for audio");
    s.last = 0;
  }
  s.frame = requestAnimationFrame(() => draw(s));
}

function queue(s, raw) {
  if (!s.rate || !raw.byteLength || raw.byteLength % 2) return;
  const audio = s.audio;
  if (audio.state !== "running" || s.next - audio.currentTime > 0.55) return;
  const input = new DataView(raw);
  const clip = audio.createBuffer(1, raw.byteLength / 2, s.rate);
  const channel = clip.getChannelData(0);
  for (let i = 0; i < channel.length; i++) channel[i] = input.getInt16(i * 2, true) / 32768;
  const node = audio.createBufferSource();
  node.buffer = clip;
  node.connect(s.analyser);
  if (s.next < audio.currentTime + 0.008) s.next = audio.currentTime + 0.14;
  node.start(s.next);
  s.next += clip.duration;
  if (!s.last || performance.now() - s.last > 1200) statusLine("Live", true);
  s.last = performance.now();
}

form.onsubmit = async event => {
  event.preventDefault();
  if (session) return;
  el("error").textContent = "";
  el("play").disabled = true;
  statusLine("Connecting");
  try {
    const audio = new AudioContext();
    const s = session = {audio, next:0, last:0, levels:new Float32Array(520)};
    await audio.resume();
    if (session !== s) return;
    s.analyser = audio.createAnalyser();
    s.analyser.fftSize = 4096;
    s.analyser.smoothingTimeConstant = 0.6;
    s.bins = new Float32Array(s.analyser.frequencyBinCount);
    s.gain = audio.createGain();
    s.gain.gain.value = volume.value / 100;
    s.analyser.connect(s.gain).connect(audio.destination);
    const url = new URL("/listen", location.href);
    url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
    const socket = s.socket = new WebSocket(url);
    socket.binaryType = "arraybuffer";
    s.timer = setTimeout(() => stop("Connection timed out. Try again."), 12000);
    socket.onopen = () => {
      if (session === s) {
        socket.send(password.value);
        password.value = "";
      }
    };
    socket.onmessage = ({data}) => {
      if (session !== s) return;
      if (typeof data !== "string") return queue(s, data);
      if (s.rate || data !== "24000") return stop("Unsupported stream.");
      clearTimeout(s.timer);
      s.rate = Number(data);
      form.hidden = true;
      el("player").hidden = false;
      statusLine("Waiting for audio");
      draw(s);
    };
    socket.onclose = ({code}) => {
      if (session !== s) return;
      const errors = {4401:"Incorrect password. Try again.", 4403:"All listener slots are in use.",
        4429:"Too many attempts. Wait a moment and try again."};
      stop(errors[code] || "Stream disconnected. Press Play to reconnect.");
    };
  } catch {
    stop("Could not start playback. Check your browser audio settings.");
  }
};
volume.oninput = () => { if (session?.gain) session.gain.gain.value = volume.value / 100; };
el("stop").onclick = () => stop();
el("expand").onclick = async () => {
  try { await wave.requestFullscreen(); } catch { wave.classList.add("large"); }
};
wave.onclick = () => {
  if (document.fullscreenElement) document.exitFullscreen();
  wave.classList.remove("large");
};
document.addEventListener("keydown", e => { if (e.key === "Escape") wave.classList.remove("large"); });
window.addEventListener("pagehide", () => stop());
