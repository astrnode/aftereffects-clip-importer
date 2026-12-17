import { readFileSync } from "node:fs";
import { URL as NodeURL } from "node:url";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const html = readFileSync(new NodeURL("../../clipbridge/web/index.html", import.meta.url), "utf8");
const byId = id => document.getElementById(id);
const windowListeners = [];

function dragEvent(type, files) {
  const event = new Event(type, { cancelable: true });
  Object.defineProperty(event, "dataTransfer", { value: { types: ["Files"], files } });
  window.dispatchEvent(event);
  return event;
}

function clip(overrides = {}) {
  return {
    name: "Sample",
    canvas: [32, 24],
    crop: [0, 0, 24, 18],
    fps: 24,
    start: 1,
    end: 7,
    current: 2,
    timelineId: 1,
    timelines: [{ id: 1, name: "First cut" }, { id: 2, name: "Second cut" }],
    warnings: ["Approximate vector brush"],
    tracks: [
      { id: 10, name: "A", kind: "animation", visible: true,
        cels: [{ id: 101, name: "01" }, { id: 102, name: "02" }],
        exposures: [{ cel: 101, start: 1, end: 4 }, { cel: 102, start: 4, end: 7 }] },
      { id: 20, name: "B", kind: "animation", visible: false,
        cels: [{ id: 201, name: "01" }], exposures: [{ cel: 201, start: 1, end: 7 }] },
    ],
    ...overrides,
  };
}

async function startDesktop({ document = null, project = null, handlers = {} } = {}) {
  const events = new Map();
  const defaults = {
    launch_info: () => ({ document, project }),
    choose_clip: () => "/fixtures/Sample.clip",
    open_clip: () => clip(),
    render_preview: () => [137, 80, 78, 71],
    camera_outline: () => [[0, 0], [1, 0], [1, 1], [0, 1]],
  };
  const invoke = vi.fn(async (command, args) => {
    const handler = handlers[command] ?? defaults[command];
    if (!handler) throw new Error("Unexpected Tauri command: " + command);
    return handler(args);
  });
  vi.stubGlobal("__TAURI__", { core: { invoke }, event: {
    listen: (name, callback) => events.set(name, callback),
  } });
  await import("../../clipbridge/web/viewer.js");
  return { invoke, events };
}

function change(id, value) {
  byId(id).value = value;
  byId(id).dispatchEvent(new Event("change"));
}

beforeEach(() => {
  vi.resetModules();
  const addEventListener = window.addEventListener.bind(window);
  vi.spyOn(window, "addEventListener").mockImplementation((type, listener, options) => {
    windowListeners.push([type, listener, options]);
    addEventListener(type, listener, options);
  });
  document.body.innerHTML = new DOMParser().parseFromString(html, "text/html").body.innerHTML;
  let objectUrl = 0;
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL() { return "blob:preview-" + ++objectUrl; }
    static revokeObjectURL() {}
  });
});

afterEach(() => {
  windowListeners.splice(0).forEach(args => window.removeEventListener(...args));
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.classList.remove("dragging");
  document.body.replaceChildren();
});

describe("desktop viewer", () => {
  it("opens a CLIP, shows exposures and warnings, and previews a selected drawing", async () => {
    const { invoke } = await startDesktop();
    byId("browse").click();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("open_clip", { path: "/fixtures/Sample.clip" }));
    await vi.waitFor(() => expect(byId("picture").src).toBe("blob:preview-1"));
    expect(byId("document-name").textContent).toBe("Sample");
    expect(byId("warnings").textContent).toContain("Approximate vector brush");
    expect(document.querySelector(".exposure.active").textContent).toBe("01");

    byId("hidden-tracks").click();
    const hiddenTrack = document.querySelector(".track-hidden .track-select");
    expect(hiddenTrack.textContent).toBe("B");
    hiddenTrack.click();
    expect(byId("folder").value).toBe("20");
    document.querySelector(".track-select").click();
    byId("drawings").querySelectorAll("button")[1].click();
    expect(byId("frame-label").textContent).toBe("Drawing 02");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 2, cel: 102, view: "canvas" }));

    byId("back-to-frame").click();
    expect(byId("frame-label").textContent).toBe("Frame 2 / 6");
    document.querySelectorAll(".exposure")[1].click();
    expect(byId("frame-label").textContent).toBe("Frame 4 / 6");
    expect(document.querySelector(".exposure.active").textContent).toBe("02");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 4, cel: null, view: "canvas" }));
  });

  it("defaults to the camera guide and keeps an available view when switching timelines", async () => {
    const first = clip({ cameraSize: [24, 18] });
    const second = clip({ timelineId: 2, current: 5, cameraSize: [24, 18] });
    const { events, invoke } = await startDesktop({ handlers: {
      open_clip: () => first, select_timeline: () => second,
    } });
    events.get("clip-drag")({ payload: true });
    expect(document.body.classList.contains("dragging")).toBe(true);
    await events.get("clip-drop")({ payload: "/fixtures/Sample.clip" });
    expect(byId("viewport").value).toBe("camera");
    expect(invoke).toHaveBeenCalledWith("camera_outline", { frame: 2 });

    change("viewport", "1");
    change("timeline", "2");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 5, cel: null, view: "crop" }));
    expect(byId("viewport").value).toBe("1");
    expect(byId("viewport").selectedOptions[0].textContent).toBe("Fixed crop preview");
  });

  it("uses the selected crop to export into the After Effects project", async () => {
    const { invoke } = await startDesktop({ document: clip(), project: "Example.aep", handlers: {
      export_animation: () => ({ count: 2, warnings: [], sentToAfterEffects: true }),
    } });
    expect(byId("export").textContent).toBe("Import as Comp");
    expect(byId("import-target").textContent).toContain("Example.aep");
    change("viewport", "1");
    byId("export").click();
    await vi.waitFor(() => expect(byId("status").textContent).toBe("Sent 2 drawings to Example.aep."));
    expect(invoke).toHaveBeenCalledWith("export_animation", { crop: true });
    expect(byId("export").textContent).toBe("Export for After Effects");
    expect(byId("import-target").hidden).toBe(true);
  });

  it("reports unsupported files and shows the saved script if the handoff fails", async () => {
    const { events, invoke } = await startDesktop({ document: clip(), project: "Example.aep", handlers: {
      export_animation: () => ({ warnings: [], handoffError: "Permission denied.", script: "/out/Import into After Effects.jsx" }),
    } });
    await events.get("clip-drop")({ payload: "/fixtures/Sample.png" });
    expect(byId("status").textContent).toContain("Choose a Clip Studio Paint .clip file.");
    expect(invoke).not.toHaveBeenCalledWith("open_clip", expect.anything());
    byId("export").click();
    await vi.waitFor(() => expect(byId("status").textContent).toContain("/out/Import into After Effects.jsx"));
    expect(byId("status").classList.contains("error")).toBe(true);
  });
});

it("uses the local viewer API for a browser upload and its frame preview", async () => {
  vi.stubGlobal("__TAURI__", undefined);
  window.location.hash = "fixture-token";
  const fetch = vi.fn(async (path) => {
    if (path === "/api/document") return { ok: true, json: async () => null };
    if (path === "/api/open") return { ok: true, json: async () => clip() };
    if (path === "/api/frame?frame=2&crop=0") return { ok: true, blob: async () => new Blob() };
    throw new Error("Unexpected viewer route: " + path);
  });
  vi.stubGlobal("fetch", fetch);
  try {
    await import("../../clipbridge/web/viewer.js");
    const file = new File(["fixture"], "Sample.clip");
    Object.defineProperty(byId("file"), "files", { value: [file] });
    byId("file").dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(byId("picture").src).toBe("blob:preview-1"));
    expect(fetch).toHaveBeenCalledWith("/api/open", {
      method: "POST", body: file, headers: { "X-Clip-Bridge": "fixture-token", "X-Clip-Name": "Sample.clip" },
    });
    expect(fetch).toHaveBeenCalledWith("/api/frame?frame=2&crop=0", {
      headers: { "X-Clip-Bridge": "fixture-token" },
    });
  } finally {
    window.location.hash = "";
  }
});

it("draws the camera outline on the loaded preview and hides it in the canvas view", async () => {
  const context = { clearRect: vi.fn(), fill: vi.fn(), stroke: vi.fn() };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context);
  vi.stubGlobal("Path2D", class {
    moveTo() {}
    lineTo() {}
    closePath() {}
    rect() {}
  });
  const picture = byId("picture");
  Object.defineProperties(picture, { naturalWidth: { value: 32 }, naturalHeight: { value: 24 } });
  await startDesktop({ document: clip({ cameraSize: [24, 18] }) });
  await vi.waitFor(() => expect(picture.src).toBe("blob:preview-1"));
  picture.dispatchEvent(new Event("load"));
  expect(context.clearRect).toHaveBeenCalledWith(0, 0, 32, 24);
  expect(context.fill).toHaveBeenCalledWith(expect.any(Path2D), "evenodd");
  expect(byId("camera-guide").hidden).toBe(false);
  change("viewport", "0");
  picture.dispatchEvent(new Event("load"));
  expect(byId("camera-guide").hidden).toBe(true);
});

it("advances playback by elapsed frames, wraps the timeline, and pauses", async () => {
  let advance;
  let ticket = 0;
  vi.stubGlobal("requestAnimationFrame", vi.fn(callback => {
    advance = callback;
    return ++ticket;
  }));
  const cancel = vi.fn();
  vi.stubGlobal("cancelAnimationFrame", cancel);
  const { invoke } = await startDesktop({ document: clip() });
  const play = byId("play");
  play.click();
  expect(play.getAttribute("aria-label")).toBe("Pause animation");
  advance(0);
  advance(125);
  expect(byId("frame-label").textContent).toBe("Frame 5 / 6");
  advance(250);
  expect(byId("frame-label").textContent).toBe("Frame 2 / 6");
  play.click();
  expect(cancel).toHaveBeenCalledWith(ticket);
  expect(play.getAttribute("aria-label")).toBe("Play animation");
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 2, cel: null, view: "canvas" }));
});

it("reports desktop invocation errors and restores the controls after cancellation", async () => {
  const handlers = {
    choose_clip: () => { throw new Error("Cannot open the file picker"); },
    select_timeline: () => { throw new Error("Timeline unavailable"); },
    open_clip: () => { throw new Error("Cannot read drawing"); },
    render_preview: () => { throw new Error("Preview failed"); },
    export_animation: () => { throw new Error("Export failed"); },
  };
  const { events } = await startDesktop({ document: clip(), handlers });
  await vi.waitFor(() => expect(byId("status").textContent).toBe("Preview failed"));
  byId("open").click();
  await vi.waitFor(() => expect(byId("status").textContent).toBe("Cannot open the file picker"));
  await events.get("clip-drop")({ payload: "/fixtures/Sample.clip" });
  expect(byId("status").textContent).toBe("Cannot read drawing");

  change("timeline", "2");
  await vi.waitFor(() => expect(byId("status").textContent).toBe("Timeline unavailable"));
  expect(byId("timeline").value).toBe("1");

  byId("export").click();
  await vi.waitFor(() => expect(byId("status").textContent).toBe("Export failed"));
  handlers.export_animation = () => null;
  byId("export").click();
  await vi.waitFor(() => expect(byId("status").hidden).toBe(true));
  expect(byId("export").disabled).toBe(false);
});

it("reports an unavailable launch context", async () => {
  await startDesktop({ handlers: { launch_info: () => { throw new Error("Desktop unavailable"); } } });
  expect(byId("status").textContent).toBe("Desktop unavailable");
  expect(byId("status").classList.contains("error")).toBe(true);
});

it("uses the browser file picker, handles drag feedback, and downloads the export", async () => {
  vi.stubGlobal("__TAURI__", undefined);
  vi.stubGlobal("setTimeout", vi.fn(callback => { callback(); }));
  const file = new File(["fixture"], "Sample.clip");
  const download = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  const pick = vi.spyOn(byId("file"), "click").mockImplementation(() => {});
  let opened = false;
  const fetch = vi.fn(async path => {
    switch (path) {
      case "/api/document":
        return { ok: true, json: async () => opened ? clip({ warnings: ["Export warning"] }) : null };
      case "/api/open":
        if (!opened) {
          opened = true;
          return { ok: false, json: async () => ({ error: "Upload failed" }) };
        }
        return { ok: true, json: async () => clip() };
      case "/api/timeline?id=2":
        return { ok: true, json: async () => clip({ timelineId: 2 }) };
      case "/api/frame?frame=2&crop=0":
      case "/api/export?crop=0":
        return { ok: true, blob: async () => new Blob() };
      default:
        throw new Error("Unexpected viewer route: " + path);
    }
  });
  vi.stubGlobal("fetch", fetch);
  await import("../../clipbridge/web/viewer.js");
  byId("browse").click();
  expect(pick).toHaveBeenCalledOnce();
  expect(dragEvent("dragover", [file]).defaultPrevented).toBe(true);
  expect(document.body.classList.contains("dragging")).toBe(true);
  dragEvent("dragleave", []);
  expect(document.body.classList.contains("dragging")).toBe(false);
  dragEvent("drop", [file]);
  await vi.waitFor(() => expect(byId("status").textContent).toBe("Upload failed"));
  dragEvent("drop", [file]);
  await vi.waitFor(() => expect(byId("picture").src).toBe("blob:preview-1"));
  change("timeline", "2");
  await vi.waitFor(() => expect(byId("timeline").value).toBe("2"));
  await vi.waitFor(() => expect(byId("export").disabled).toBe(false));
  expect(fetch).toHaveBeenCalledWith("/api/timeline?id=2", {
    method: "POST", headers: { "X-Clip-Bridge": "" },
  });
  byId("export").click();
  await vi.waitFor(() => expect(byId("warnings").textContent).toContain("Export warning"));
  expect(download.mock.instances[0].download).toBe("Sample - Clip Bridge.zip");
  expect(byId("status").textContent).toContain("Export downloaded");
});
