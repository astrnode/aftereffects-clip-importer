"use strict";

const byId = id => document.getElementById(id);
const fileInput = byId("file");
const picture = byId("picture");
const cameraGuide = byId("camera-guide");
const scrub = byId("scrub");
const play = byId("play");
const status = byId("status");
const crop = byId("viewport");
const folder = byId("folder");
const token = window.location.hash.slice(1);
const desktop = window.__TAURI__;
let afterEffectsProject = null;
let clip = null;
let selectedCel = null;
let pictureURL = null;
let pictureOutline = null;
let latest = 0;
let rendering = false;
let busy = false;
let playStart = null;
let startFrame = 0;
let raf = null;

async function request(path, options = {}) {
  const response = await fetch(path, {
    ...options,
    headers: {"X-Clip-Bridge": token, ...options.headers}
  });
  if (!response.ok) {
    const body = await response.json();
    throw new Error(body.error);
  }
  return response;
}

function message(text, error = false) {
  status.textContent = text;
  status.hidden = !text;
  status.classList.toggle("error", error);
}

function lock(value) {
  busy = value;
  for (const id of ["open", "browse", "export", "timeline", "viewport"]) {
    byId(id).disabled = value || (id === "export" && !clip);
  }
}

async function load(file) {
  if (!file || busy) return;
  const filename = typeof file === "string" ? file.split(/[\\/]/).pop() : file.name;
  if (!/\.clip$/i.test(filename)) {
    message("Choose a Clip Studio Paint .clip file.", true);
    return;
  }
  pause();
  lock(true);
  message("Opening " + filename + "…");
  try {
    const metadata = desktop ? await desktop.core.invoke("open_clip", {path: file}) :
      await (await request("/api/open", {
        method: "POST", body: file, headers: {"X-Clip-Name": encodeURIComponent(filename)}
      })).json();
    openDocument(metadata);
    message("");
  } catch (error) {
    message(error?.message ?? String(error), true);
  } finally {
    lock(false);
    fileInput.value = "";
  }
}

function option(value, text) {
  const node = document.createElement("option");
  node.value = value;
  node.textContent = text;
  return node;
}

function openDocument(data, preserveView = false) {
  const hadCamera = Boolean(clip?.cameraSize);
  clip = data;
  selectedCel = null;
  pictureOutline = null;
  cameraGuide.hidden = true;
  byId("drop").hidden = true;
  byId("workspace").hidden = false;
  document.querySelector(".file-info").hidden = false;
  byId("document-name").textContent = clip.name;
  const cameraSize = clip.cameraSize ? "  /  " + clip.cameraSize.join(" × ") + " camera" : "";
  byId("document-specs").textContent = clip.canvas.join(" × ") + "  /  " + clip.fps + " fps  /  " +
    (clip.end - clip.start) + " frames" + cameraSize;
  const timelines = clip.timelines.length ? clip.timelines : [{id: clip.timelineId, name: clip.timeline}];
  byId("timeline").replaceChildren(...timelines.map(t => option(t.id, t.name)));
  byId("timeline").value = clip.timelineId;
  const hasCamera = Boolean(desktop && clip.cameraSize);
  const previousView = crop.value;
  const cropOption = option("1", hasCamera ? "Fixed crop preview" : "Output crop");
  cropOption.disabled = !clip.crop;
  const views = [option("0", "Full canvas"), cropOption];
  if (hasCamera) views.unshift(option("camera", "Camera guide"));
  crop.replaceChildren(...views);
  const previousAvailable = views.some(view => view.value === previousView && !view.disabled);
  if (hasCamera && (!preserveView || !hadCamera || !previousAvailable)) crop.value = "camera";
  else crop.value = previousAvailable ? previousView : "0";
  const folders = clip.tracks.filter(t => t.cels.length && (t.kind === "animation" || clip.timelines.length === 0));
  folder.replaceChildren(...folders.map(t => option(t.id, t.name)));
  folder.disabled = folders.length === 0;
  folder.value = (folders.find(t => t.visible && t.exposures.length) || folders[0])?.id ?? "";
  scrub.min = clip.start;
  scrub.max = clip.end - 1;
  showWarnings(clip.warnings);
  showDrawings();
  showTracks();
  seek(clip.current);
}

function showWarnings(warnings) {
  const section = byId("warnings");
  section.hidden = warnings.length === 0;
  section.querySelector("ul").replaceChildren(...warnings.map(warning => {
    const item = document.createElement("li");
    item.textContent = warning;
    return item;
  }));
}

function showDrawings() {
  const track = clip.tracks.find(t => t.id === Number(folder.value));
  const buttons = (track?.cels || []).map(cel => {
    const button = document.createElement("button");
    button.textContent = cel.name;
    button.title = track.name + " · " + cel.name;
    button.setAttribute("aria-pressed", String(selectedCel?.id === cel.id));
    button.addEventListener("click", () => {
      pause();
      selectedCel = cel;
      showDrawings();
      updateLabel();
      refresh();
    });
    return button;
  });
  byId("drawings").replaceChildren(...buttons);
  byId("back-to-frame").hidden = !selectedCel;
}

function showTracks() {
  const tracks = clip.tracks.filter(t => t.kind === "animation" && (t.visible || byId("hidden-tracks").checked));
  const duration = clip.end - clip.start;
  byId("tracks").replaceChildren(...tracks.map(track => {
    const row = document.createElement("div");
    row.className = "track" + (track.visible ? "" : " track-hidden");
    const label = document.createElement("button");
    label.className = "track-select";
    label.textContent = track.name;
    label.disabled = !track.cels.length;
    label.addEventListener("click", () => {
      folder.value = track.id;
      showDrawings();
    });
    const lane = document.createElement("div");
    lane.className = "lane";
    for (const exposure of track.exposures) {
      const cel = track.cels.find(c => c.id === exposure.cel);
      const mark = document.createElement("button");
      mark.className = "exposure";
      mark.textContent = cel.name;
      mark.style.left = (exposure.start - clip.start) * 100 / duration + "%";
      mark.style.width = (exposure.end - exposure.start) * 100 / duration + "%";
      mark.dataset.start = exposure.start;
      mark.dataset.end = exposure.end;
      const details = `${track.name} ${cel.name} · frames ${exposure.start}–${exposure.end - 1} · ${exposure.end - exposure.start} frames`;
      mark.title = details;
      mark.setAttribute("aria-label", details);
      mark.addEventListener("click", () => {
        pause();
        folder.value = track.id;
        showDrawings();
        seek(exposure.start);
      });
      lane.append(mark);
    }
    row.append(label, lane);
    return row;
  }));
  updateLabel();
}

function updateLabel() {
  const frame = Number(scrub.value);
  const label = byId("frame-label");
  label.textContent = selectedCel ? "Drawing " + selectedCel.name : `Frame ${frame} / ${clip.end - 1}`;
  for (const mark of document.querySelectorAll(".exposure")) {
    mark.classList.toggle("active", !selectedCel && frame >= Number(mark.dataset.start) && frame < Number(mark.dataset.end));
  }
}

function seek(frame) {
  if (selectedCel) {
    selectedCel = null;
    showDrawings();
  }
  scrub.value = frame;
  updateLabel();
  refresh();
}

function refresh() {
  if (selectedCel || crop.value !== "camera") cameraGuide.hidden = true;
  latest++;
  if (!rendering) void drawPreview();
}

function drawCameraGuide() {
  const {naturalWidth: width, naturalHeight: height} = picture;
  if (!pictureOutline || !width || !height || selectedCel || crop.value !== "camera") {
    cameraGuide.hidden = true;
    return;
  }
  if (cameraGuide.width !== width) cameraGuide.width = width;
  if (cameraGuide.height !== height) cameraGuide.height = height;
  const context = cameraGuide.getContext("2d");
  const edge = new Path2D();
  const [[left, top], ...corners] = pictureOutline;
  edge.moveTo(left * width, top * height);
  for (const [x, y] of corners) edge.lineTo(x * width, y * height);
  edge.closePath();
  const mask = new Path2D(edge);
  mask.rect(0, 0, width, height);
  context.clearRect(0, 0, width, height);
  context.fillStyle = "rgba(0, 0, 0, 0.62)";
  context.fill(mask, "evenodd");
  context.strokeStyle = "rgba(0, 0, 0, 0.8)";
  context.lineWidth = 5;
  context.stroke(edge);
  context.strokeStyle = "#f4efff";
  context.lineWidth = 2;
  context.stroke(edge);
  cameraGuide.hidden = false;
}

picture.addEventListener("load", drawCameraGuide);

async function drawPreview() {
  rendering = true;
  const renderId = latest;
  const previewClip = clip;
  const frame = Number(scrub.value);
  const cel = selectedCel?.id ?? null;
  const previewView = crop.value;
  const guide = previewView === "camera" && cel === null;
  try {
    let png;
    let outline = null;
    if (desktop) {
      const view = guide ? "camera" : previewView === "1" ? "crop" : "canvas";
      let bytes;
      [bytes, outline] = await Promise.all([
        desktop.core.invoke("render_preview", {frame, cel, view}),
        guide ? desktop.core.invoke("camera_outline", {frame}) : null
      ]);
      png = new Blob([bytes], {type: "image/png"});
    } else {
      const path = cel === null ? "/api/frame?frame=" + frame : "/api/cel?id=" + cel;
      png = await (await request(path + "&crop=" + previewView)).blob();
    }
    if (previewClip !== clip || previewView !== crop.value || (renderId !== latest && raf === null)) return;
    const url = URL.createObjectURL(png);
    if (pictureURL) URL.revokeObjectURL(pictureURL);
    pictureURL = url;
    pictureOutline = outline;
    picture.src = url;
  } catch (error) {
    if (renderId === latest) message(error?.message ?? String(error), true);
  } finally {
    rendering = false;
    if (renderId !== latest) void drawPreview();
  }
}

function pause() {
  if (raf !== null) cancelAnimationFrame(raf);
  raf = null;
  play.textContent = "▶";
  play.setAttribute("aria-label", "Play animation");
}

function advance(now) {
  if (playStart === null) playStart = now;
  const length = clip.end - clip.start;
  const next = clip.start + (startFrame - clip.start + Math.floor((now - playStart) * clip.fps / 1000)) % length;
  if (next !== Number(scrub.value) || selectedCel) seek(next);
  raf = requestAnimationFrame(advance);
}

function playback() {
  if (raf !== null) {
    pause();
    return;
  }
  startFrame = Number(scrub.value);
  playStart = null;
  play.textContent = "Ⅱ";
  play.setAttribute("aria-label", "Pause animation");
  raf = requestAnimationFrame(advance);
}

async function chooseFile() {
  if (busy) return;
  if (!desktop) {
    fileInput.click();
    return;
  }
  try {
    const path = await desktop.core.invoke("choose_clip");
    if (path) await load(path);
  } catch (error) {
    message(error?.message ?? String(error), true);
  }
}

for (const id of ["open", "browse"]) byId(id).addEventListener("click", chooseFile);
if (desktop) {
  desktop.event.listen("clip-drag", event => document.body.classList.toggle("dragging", event.payload));
  desktop.event.listen("clip-drop", event => load(event.payload));
} else {
  fileInput.addEventListener("change", () => load(fileInput.files[0]));
  window.addEventListener("dragover", event => {
    if (!event.dataTransfer.types.includes("Files")) return;
    event.preventDefault();
    document.body.classList.add("dragging");
  });
  window.addEventListener("dragleave", event => {
    if (!event.relatedTarget) document.body.classList.remove("dragging");
  });
  window.addEventListener("drop", event => {
    event.preventDefault();
    document.body.classList.remove("dragging");
    load(event.dataTransfer.files[0]);
  });
}

scrub.addEventListener("input", () => { pause(); seek(scrub.value); });
play.addEventListener("click", playback);
crop.addEventListener("change", refresh);
folder.addEventListener("change", () => seek(scrub.value));
byId("back-to-frame").addEventListener("click", () => seek(scrub.value));
byId("hidden-tracks").addEventListener("change", showTracks);
byId("timeline").addEventListener("change", async event => {
  pause();
  lock(true);
  try {
    const id = Number(event.target.value);
    const metadata = desktop ? await desktop.core.invoke("select_timeline", {id}) :
      await (await request("/api/timeline?id=" + id, {method: "POST"})).json();
    openDocument(metadata, true);
  } catch (error) {
    byId("timeline").value = clip.timelineId;
    message(error?.message ?? String(error), true);
  } finally {
    lock(false);
  }
});
byId("export").addEventListener("click", async () => {
  pause();
  lock(true);
  message("Rendering full-resolution drawings…");
  try {
    if (desktop) {
      const receipt = await desktop.core.invoke("export_animation", {crop: crop.value === "1"});
      if (!receipt) {
        message("");
        return;
      }
      showWarnings(receipt.warnings);
      if (receipt.sentToAfterEffects) {
        message(`Sent ${receipt.count} drawings to ${afterEffectsProject}.`);
        afterEffectsProject = null;
        updateImportTarget();
      } else {
        const saved = "Run the saved script from After Effects. " + receipt.script;
        message(receipt.handoffError ? receipt.handoffError + " " + saved : saved, Boolean(receipt.handoffError));
      }
      return;
    }
    const response = await request("/api/export?crop=" + crop.value, {method: "POST"});
    const url = URL.createObjectURL(await response.blob());
    const link = document.createElement("a");
    link.href = url;
    link.download = clip.name + " - Clip Bridge.zip";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
    message("Export downloaded. Unzip it and run Import into After Effects.jsx in After Effects.");
    const metadata = await (await request("/api/document")).json();
    showWarnings(metadata.warnings);
  } catch (error) {
    message(error?.message ?? String(error), true);
  } finally {
    lock(false);
  }
});

function updateImportTarget() {
  byId("export").textContent = afterEffectsProject ? "Import as Comp" : "Export for After Effects";
  byId("import-target").textContent = afterEffectsProject ? "After Effects project · " + afterEffectsProject : "";
  byId("import-target").hidden = !afterEffectsProject;
}

async function initialize() {
  try {
    const context = desktop ? await desktop.core.invoke("launch_info") : {
      project: null, document: await (await request("/api/document")).json()
    };
    afterEffectsProject = context.project;
    updateImportTarget();
    if (context.document) {
      openDocument(context.document);
      lock(false);
    }
  } catch (error) {
    message(error?.message ?? String(error), true);
  }
}

void initialize();
