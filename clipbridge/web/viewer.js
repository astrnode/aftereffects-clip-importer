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
let currentFrame = 0;
let view = "0";
let views = [];
let folders = [];
let folderId = "";
let hiddenTracks = false;
let warnings = [];
let dragging = false;
let notice = { text: "", error: false };

function render() {
  root.render(React.createElement(Viewer, {
    clip, busy, project: afterEffectsProject, dragging, message: notice,
    view, views, folders, folderId, frame: currentFrame, selectedCel,
    hiddenTracks, warnings, playing: raf !== null, previewURL: pictureURL,
    camera: Boolean(pictureOutline && !selectedCel && view === "camera"),
    actions: {
      chooseFile, load, dropFiles, rejectFiles, selectTimeline, selectView,
      selectFolder, selectCel, seek, playback, scrub: scrubFrame, drawCameraGuide,
      showHiddenTracks, chooseTrack, selectExposure, exportAnimation,
      dismissMessage: () => message(""),
    },
  }));
}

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
  notice = { text, error };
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

function option(value, label, isDisabled = false) {
  return { value, label, isDisabled };
}

function openDocument(data, preserveView = false) {
  const hadCamera = Boolean(clip?.cameraSize);
  clip = data;
  selectedCel = null;
  pictureOutline = null;
  const hasCamera = Boolean(desktop && clip.cameraSize);
  const previousView = view;
  views = [option("0", "Full canvas"), option("1", hasCamera ? "Fixed crop preview" : "Output crop", !clip.crop)];
  if (hasCamera) views.unshift(option("camera", "Camera guide"));
  const previousAvailable = views.some(option => option.value === previousView && !option.isDisabled);
  if (hasCamera && (!preserveView || !hadCamera || !previousAvailable)) view = "camera";
  else view = previousAvailable ? previousView : "0";
  folders = clip.tracks.filter(t => t.cels.length && (t.kind === "animation" || clip.timelines.length === 0));
  folderId = String((folders.find(t => t.visible && t.exposures.length) || folders[0])?.id ?? "");
  warnings = clip.warnings;
  seek(clip.current);
}

function selectCel(cel) {
  pause();
  selectedCel = cel;
  refresh();
}

function selectFolder(id) {
  folderId = id;
  seek(currentFrame);
}

function chooseTrack(id) {
  folderId = String(id);
  render();
}

function selectExposure(id, frame) {
  pause();
  folderId = String(id);
  seek(frame);
}

function showHiddenTracks(checked) {
  hiddenTracks = checked;
  render();
}

function selectView(value) {
  view = value;
  refresh();
}

function seek(frame) {
  selectedCel = null;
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
  if (!pictureOutline || !width || !height || selectedCel || view !== "camera") {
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
  const cel = selectedCel?.id ?? null;
  const previewView = view;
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
    if (previewClip !== clip || previewView !== view || (renderId !== latest && raf === null)) return;
    const url = URL.createObjectURL(png);
    if (pictureURL) URL.revokeObjectURL(pictureURL);
    pictureURL = url;
    pictureOutline = outline;
    render();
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
  render();
}

function advance(now) {
  if (playStart === null) playStart = now;
  const length = clip.end - clip.start;
  const next = clip.start + (startFrame - clip.start + Math.floor((now - playStart) * clip.fps / 1000)) % length;
  if (next !== currentFrame || selectedCel) seek(next);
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
  pause();
  lock(true);
  message("Rendering full-resolution drawings…");
  try {
    if (desktop) {
      const receipt = await desktop.core.invoke("export_animation", {crop: view === "1"});
      if (!receipt) {
        message("");
        return;
      }
      warnings = receipt.warnings;
      if (receipt.sentToAfterEffects) {
        message(`Sent ${receipt.count} drawings to ${afterEffectsProject}.`);
        afterEffectsProject = null;
        render();
      } else {
        const saved = "Run the saved script from After Effects. " + receipt.script;
        message(receipt.handoffError ? receipt.handoffError + " " + saved : saved, Boolean(receipt.handoffError));
      }
      return;
    }
    const response = await request("/api/export?crop=" + view, {method: "POST"});
    const url = URL.createObjectURL(await response.blob());
    const link = document.createElement("a");
    link.href = url;
    link.download = clip.name + " - Clip Bridge.zip";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
    message("Export downloaded. Unzip it and run Import into After Effects.jsx in After Effects.");
    const metadata = await (await request("/api/document")).json();
    warnings = metadata.warnings;
  } catch (error) {
    message(error?.message ?? String(error), true);
  } finally {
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
