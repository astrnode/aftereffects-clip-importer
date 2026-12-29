"use strict";

import React from "react";
import { createRoot } from "react-dom/client";
import "@astrnode/astrui/styles.css";
import "./style.css";
import { Viewer } from "./components.jsx";

const byId = id => document.getElementById(id);
export const root = createRoot(byId("app"));
const token = window.location.hash.slice(1);
const desktop = window.__TAURI__;
const macTitlebar = Boolean(desktop && navigator.userAgent.includes("Macintosh"));
let afterEffectsProject = null;
let clip = null;
let pictureURL = null;
let pictureOutline = null;
let latest = 0;
let rendering = false;
let busy = false;
let playStart = null;
let startFrame = 0;
let raf = null;
let currentFrame = 0;
let view = "canvas";
let views = viewOptions(null);
let hiddenTracks = false;
let importScope = "visibleOnTimeline";
let importFormat = "imageSequence";
let dragging = false;
let notice = { text: "", error: false, percent: null };
let exportOperation = 0;
let activeExport = null;

function render() {
  root.render(React.createElement(Viewer, {
    clip, busy, project: afterEffectsProject, dragging, message: notice,
    view, views, frame: currentFrame, importScope, importFormat, macTitlebar,
    hiddenTracks, playing: raf !== null, previewURL: pictureURL,
    camera: Boolean(pictureOutline && view === "camera"),
    actions: {
      chooseFile, load, dropFiles, rejectFiles, selectTimeline, selectView,
      playback, scrub: scrubFrame, drawCameraGuide,
      showHiddenTracks, selectImportScope, selectImportFormat, exportAnimation,
      dismissMessage: () => message(""),
    },
  }));
}

async function request(path, options = {}) {
  const response = await fetch(path, {
    ...options,
    headers: {"X-Aftereffects-Clip-Importer": token, ...options.headers}
  });
  if (!response.ok) {
    const body = await response.json();
    throw new Error(body.error);
  }
  return response;
}

function message(text, error = false, percent = null) {
  notice = { text, error, percent };
  render();
}

function lock(value) {
  busy = value;
  render();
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
  }
}

function viewOptions(metadata) {
  const hasCamera = Boolean(desktop && metadata?.cameraSize);
  const hasCrop = Boolean(metadata?.crop);
  return [
    { value: "camera", label: "Camera Guide", isDisabled: !hasCamera },
    { value: hasCamera ? "cameraCrop" : "crop", label: hasCamera || !hasCrop ? "Camera Crop" : "Output Crop", isDisabled: !hasCamera && !hasCrop },
    { value: "canvas", label: "Full Canvas" },
  ];
}

function openDocument(data, preserveView = false) {
  const hadCamera = Boolean(clip?.cameraSize);
  clip = data;
  pictureOutline = null;
  const hasCamera = Boolean(desktop && clip.cameraSize);
  const previousView = view;
  views = viewOptions(clip);
  const previousAvailable = views.some(option => option.value === previousView && !option.isDisabled);
  if (hasCamera && (!preserveView || !hadCamera || !previousAvailable)) view = "camera";
  else view = previousAvailable ? previousView : "canvas";
  seek(clip.current);
}

function showHiddenTracks(checked) {
  hiddenTracks = checked;
  render();
}

function selectImportScope(scope) {
  importScope = scope;
  render();
}

function selectImportFormat(format) {
  importFormat = format;
  render();
}

function selectView(value) {
  view = value;
  refresh();
}

function seek(frame) {
  currentFrame = Number(frame);
  refresh();
}

function scrubFrame(frame) {
  pause();
  seek(frame);
}

function refresh() {
  render();
  latest++;
  if (!rendering) void drawPreview();
}

function drawCameraGuide(event) {
  const picture = event.currentTarget;
  const cameraGuide = byId("camera-guide");
  const {naturalWidth: width, naturalHeight: height} = picture;
  if (!pictureOutline || !width || !height || view !== "camera") {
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

async function drawPreview() {
  rendering = true;
  const renderId = latest;
  const previewClip = clip;
  const frame = currentFrame;
  const previewView = view;
  const guide = previewView === "camera";
  try {
    let png;
    let outline = null;
    if (desktop) {
      let bytes;
      [bytes, outline] = await Promise.all([
        desktop.core.invoke("render_preview", {frame, cel: null, view: previewView}),
        guide ? desktop.core.invoke("camera_outline", {frame}) : null
      ]);
      png = new Blob([bytes], {type: "image/png"});
    } else {
      png = await (await request("/api/frame?frame=" + frame + "&crop=" + Number(previewView === "crop"))).blob();
    }
    if (previewClip !== clip || previewView !== view || (renderId !== latest && raf === null)) return;
    const url = URL.createObjectURL(png);
    if (pictureURL) URL.revokeObjectURL(pictureURL);
    pictureURL = url;
    pictureOutline = outline;
    render();
  } catch (error) {
    if (renderId === latest && activeExport === null) message(error?.message ?? String(error), true);
  } finally {
    rendering = false;
    if (renderId !== latest) void drawPreview();
  }
}

function pause() {
  if (raf !== null) cancelAnimationFrame(raf);
  raf = null;
  render();
}

function advance(now) {
  if (playStart === null) playStart = now;
  const length = clip.end - clip.start;
  const next = clip.start + (startFrame - clip.start + Math.floor((now - playStart) * clip.fps / 1000)) % length;
  if (next !== currentFrame) seek(next);
  raf = requestAnimationFrame(advance);
}

function playback() {
  if (raf !== null) {
    pause();
    return;
  }
  startFrame = currentFrame;
  playStart = null;
  raf = requestAnimationFrame(advance);
  render();
}

async function chooseFile() {
  if (busy) return;
  if (!desktop) {
    byId("file").click();
    return;
  }
  try {
    const path = await desktop.core.invoke("choose_clip");
    if (path) await load(path);
  } catch (error) {
    message(error?.message ?? String(error), true);
  }
}

function setDragging(active) {
  dragging = active;
  render();
}

function dropFiles(files) {
  if (!desktop) load(files[0]);
}

function rejectFiles() {
  message("Choose a Clip Studio Paint .clip file.", true);
}

if (desktop) {
  desktop.event.listen("export-progress", ({payload}) => {
    if (activeExport !== null && payload.operationId === activeExport) {
      message(payload.message, false, payload.percent);
    }
  });
  desktop.event.listen("clip-drag", event => setDragging(event.payload));
  desktop.event.listen("clip-drop", event => {
    setDragging(false);
    return load(event.payload);
  });
} else {
  window.addEventListener("dragover", event => {
    if (!event.dataTransfer.types.includes("Files")) return;
    event.preventDefault();
    setDragging(true);
  });
  window.addEventListener("dragleave", event => {
    if (!event.relatedTarget) setDragging(false);
  });
  window.addEventListener("drop", event => {
    setDragging(false);
    if (event.defaultPrevented) return;
    event.preventDefault();
    load(event.dataTransfer.files[0]);
  });
}

async function selectTimeline(value) {
  pause();
  lock(true);
  try {
    const id = Number(value);
    const metadata = desktop ? await desktop.core.invoke("select_timeline", {id}) :
      await (await request("/api/timeline?id=" + id, {method: "POST"})).json();
    openDocument(metadata, true);
  } catch (error) {
    message(error?.message ?? String(error), true);
  } finally {
    lock(false);
  }
}

async function exportAnimation() {
  if (busy || !clip) return;
  pause();
  lock(true);
  if (desktop) {
    activeExport = ++exportOperation;
    message("Choose where to save the exported drawings", false, 0);
  } else {
    message("Rendering full-resolution drawings…");
  }
  try {
    const crop = view === "crop";
    if (desktop) {
      const receipt = await desktop.core.invoke("export_animation", {crop, importScope, importFormat, operationId: activeExport});
      if (!receipt) {
        message("");
        return;
      }
      const saved = "Run the saved script from After Effects. " + receipt.script;
      if (receipt.sentToAfterEffects) {
        const status = receipt.importStatus;
        if (status?.status === "complete") {
          message(`Imported ${receipt.count} drawings into ${afterEffectsProject}.`, false, 100);
        } else if (status?.status === "error") {
          message(status.message + " " + saved, true);
        } else if (status?.status === "deferred") {
          message(status.message);
        } else {
          message(`Sent ${receipt.count} drawings to ${afterEffectsProject}.`, false, 100);
        }
        afterEffectsProject = null;
        render();
      } else {
        message(receipt.handoffError ? receipt.handoffError + " " + saved : saved,
          Boolean(receipt.handoffError), receipt.handoffError ? null : 100);
      }
      return;
    }
    const response = await request("/api/export?" + new URLSearchParams({crop: Number(crop), importScope, importFormat}), {method: "POST"});
    const url = URL.createObjectURL(await response.blob());
    const link = document.createElement("a");
    link.href = url;
    link.download = clip.name + " - After Effects Clip Importer.zip";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
    message("Export downloaded. Unzip it and run Import into After Effects.jsx in After Effects.");
  } catch (error) {
    message(error?.message ?? String(error), true);
  } finally {
    activeExport = null;
    lock(false);
  }
}

async function initialize() {
  try {
    const context = desktop ? await desktop.core.invoke("launch_info") : {
      project: null, document: await (await request("/api/document")).json()
    };
    afterEffectsProject = context.project;
    render();
    if (context.document) {
      openDocument(context.document);
      lock(false);
    }
  } catch (error) {
    message(error?.message ?? String(error), true);
  }
}

render();
void initialize();
