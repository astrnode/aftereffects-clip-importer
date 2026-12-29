import { readFileSync } from "node:fs";
import { URL as NodeURL } from "node:url";
import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const html = readFileSync(new NodeURL("../../clipbridge/web/index.html", import.meta.url), "utf8");
const byId = id => document.getElementById(id);
const windowListeners = [];
let root;

async function startViewer() {
  await act(async () => {
    ({ root } = await import("../../clipbridge/web/viewer.js"));
  });
}

async function click(element) {
  await act(async () => element.click());
}

const statusText = () => byId("status").querySelector('[role="status"], [role="alert"]')?.textContent ?? "";
const selected = id => document.querySelector(`input[name="${id}"]`).value;
const viewButton = (name, pressed) => within(screen.getByRole("group", { name: "View" })).getByRole("button", { name, pressed });
const dropButton = () => screen.getByRole("button", { name: /Drop a .clip file/ });
const dropzone = () => byId("drop").firstElementChild;
const exposure = () => document.querySelector('[aria-label="A exposures"]');
const activeExposure = () => exposure().querySelector('[aria-pressed="true"]');
const tracks = () => document.querySelectorAll("#tracks .track");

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

async function startDesktop({ document = null, project = null, handlers = {}, userAgent = "Windows NT 10.0" } = {}) {
  vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue(userAgent);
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
  await startViewer();
  return { invoke, events };
}

async function change(id, label) {
  await act(async () => fireEvent.keyDown(byId(id), { key: "ArrowDown" }));
  await click(screen.getByRole("option", { name: label }));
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

afterEach(async () => {
  if (root) await act(async () => root.unmount());
  root = undefined;
  windowListeners.splice(0).forEach(args => window.removeEventListener(...args));
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("desktop viewer", () => {
  it("opens a CLIP, shows exposures, and seeks to a selected exposure", async () => {
    const { invoke } = await startDesktop();
    expect(screen.queryByRole("complementary", { name: "Settings" })).toBeNull();
    expect(screen.getByRole("button", { name: "Show settings", expanded: false }).disabled).toBe(true);
    await click(dropButton());
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("open_clip", { path: "/fixtures/Sample.clip" }));
    await vi.waitFor(() => expect(byId("picture").src).toBe("blob:preview-1"));
    expect(screen.getByRole("button", { name: "Hide settings", expanded: true }).disabled).toBe(false);
    const settings = within(screen.getByRole("complementary", { name: "Settings" }));
    expect(settings.getByText("Sample.clip")).toBe(byId("document-name"));
    for (const value of ["32 × 24 px", "24 fps", "6 frames"]) {
      expect(settings.getByText(value).closest("dl")).toBe(byId("document-specs"));
    }
    expect(screen.queryByRole("heading", { name: "Drawings" })).toBeNull();
    expect(byId("play").closest("footer")).toBeTruthy();
    expect(screen.queryByText("Import notes")).toBeNull();
    expect(activeExposure().textContent).toBe("01");

    await click(byId("hidden-tracks"));
    expect(tracks()[1].querySelector(".track-name").textContent).toBe("B");
    await click(tracks()[1].querySelector('[aria-label="B exposures"] button'));
    expect(byId("frame-label").textContent).toBe("Frame 1 / 6");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 1, cel: null, view: "canvas" }));
    await click(exposure().querySelectorAll("button")[1]);
    expect(byId("frame-label").textContent).toBe("Frame 4 / 6");
    expect(activeExposure().textContent).toBe("02");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 4, cel: null, view: "canvas" }));
  });

  it("reserves space for native macOS controls in the title bar", async () => {
    await startDesktop({ userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X)" });
    const titlebar = screen.getByRole("banner", { name: "After Effects Clip Importer" });
    expect(titlebar.classList.contains("topbar-macos")).toBe(true);
    expect(titlebar.querySelector("[data-tauri-drag-region]")).toBeTruthy();
    expect(within(titlebar).getByRole("group", { name: "View" })).toBeTruthy();
    expect(within(titlebar).getByRole("button", { name: "Open .clip" })).toBeTruthy();
    expect(within(titlebar).getByRole("button", { name: "Show settings" }).disabled).toBe(true);
  });

  it("defaults to the camera guide and keeps an available view when switching timelines", async () => {
    const first = clip({ cameraSize: [24, 18] });
    const second = clip({ timelineId: 2, current: 5, cameraSize: [24, 18] });
    const { events, invoke } = await startDesktop({ handlers: {
      open_clip: () => first, select_timeline: () => second,
    } });
    await act(async () => events.get("clip-drag")({ payload: true }));
    expect(dropzone().classList.contains("border-accent")).toBe(true);
    await act(async () => events.get("clip-drop")({ payload: "/fixtures/Sample.clip" }));
    expect(viewButton("Camera Guide", true)).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("camera_outline", { frame: 2 });
    await act(async () => events.get("clip-drag")({ payload: true }));
    expect(screen.getByText("Drop a .clip file to open it.")).toBeTruthy();
    await act(async () => events.get("clip-drag")({ payload: false }));

    await click(viewButton("Camera Crop", false));
    await change("timeline", "Second cut");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 5, cel: null, view: "cameraCrop" }));
    expect(viewButton("Camera Crop", true)).toBeTruthy();
  });

  it("uses the selected crop, artwork scope, and frame format to export into After Effects", async () => {
    const { invoke } = await startDesktop({ document: clip(), project: "Example.aep", handlers: {
      export_animation: () => ({ count: 2, warnings: [], sentToAfterEffects: true }),
    } });
    expect(byId("export").textContent).toBe("Import as Comp");
    expect(byId("import-target").textContent).toContain("Example.aep");
    const visible = screen.getByRole("button", { name: "Visible on Timeline", pressed: true });
    const everything = screen.getByRole("button", { name: "Everything", pressed: false });
    await click(everything);
    expect(visible.getAttribute("aria-pressed")).toBe("false");
    const formats = within(screen.getByRole("group", { name: "Import frames as" }));
    expect(formats.getByRole("button", { name: "Image Sequence", pressed: true })).toBeTruthy();
    await click(formats.getByRole("button", { name: "Individual Images", pressed: false }));
    const titlebar = within(screen.getByRole("banner", { name: "After Effects Clip Importer" }));
    await click(titlebar.getByRole("button", { name: "Hide settings", expanded: true }));
    expect(screen.queryByRole("complementary", { name: "Settings" })).toBeNull();
    await click(titlebar.getByRole("button", { name: "Show settings", expanded: false }));
    expect(screen.getByRole("button", { name: "Everything", pressed: true })).toBe(everything);
    expect(formats.getByRole("button", { name: "Individual Images", pressed: true })).toBeTruthy();
    await click(viewButton("Output Crop", false));
    await click(byId("export"));
    await vi.waitFor(() => expect(statusText()).toBe("Sent 2 drawings to Example.aep. · 100%"));
    expect(invoke).toHaveBeenCalledWith("export_animation", {
      crop: true, importScope: "everything", importFormat: "individualImages", operationId: 1,
    });
    expect(byId("export").textContent).toBe("Export to After Effects");
    expect(byId("import-target").hidden).toBe(true);
  });

  it("shows the matching illustrated tooltip when each frame format receives focus", async () => {
    await startDesktop({ document: clip() });
    const settings = within(screen.getByRole("group", { name: "Import frames as" }));
    const entry = new DOMParser().parseFromString(html, "text/html");
    const preloadedImages = Array.from(entry.head.querySelectorAll('link[rel="preload"][as="image"]'))
      .map(link => link.getAttribute("href"));
    const options = [
      ["Image Sequence", "image-sequence-tooltip.png", "exposure timing preserved using time remapping"],
      ["Individual Images", "individual-images-tooltip.png", "separate images in a precomp"],
    ];
    for (const [label, file, description] of options) {
      expect(preloadedImages).toContain("./" + file);
      const button = settings.getByRole("button", { name: label });
      await act(async () => button.focus());
      const tooltip = screen.getByRole("tooltip");
      expect(button.getAttribute("aria-describedby")).toBe(tooltip.id);
      expect(tooltip.textContent).toContain(description);
      expect(tooltip.querySelector("img").getAttribute("src")).toContain(file);
      await act(async () => fireEvent.keyDown(button, { key: "Escape" }));
      expect(screen.queryByRole("tooltip")).toBeNull();
    }
  });

  it("shows a text-only settings tooltip for each artwork scope", async () => {
    await startDesktop({ document: clip() });
    const scopes = within(screen.getByRole("group", { name: "Artwork to import" }));
    const options = [
      ["Visible on Timeline", "Includes visible artwork and cels used anywhere in the selected timeline."],
      ["Everything", "Includes hidden artwork and cels that aren’t assigned to the timeline."],
    ];
    for (const [label, description] of options) {
      const button = scopes.getByRole("button", { name: label });
      await act(async () => button.focus());
      const tooltip = screen.getByRole("tooltip");
      expect(button.getAttribute("aria-describedby")).toBe(tooltip.id);
      expect(tooltip.classList.contains("settings-tooltip")).toBe(true);
      expect(tooltip.textContent).toBe(description);
      expect(tooltip.querySelector("img")).toBeNull();
      await act(async () => fireEvent.keyDown(button, { key: "Escape" }));
      expect(screen.queryByRole("tooltip")).toBeNull();
    }
  });

  it("shows actual export and import progress until the composition is complete", async () => {
    let complete;
    const operation = new Promise(resolve => { complete = resolve; });
    const { events, invoke } = await startDesktop({ document: clip(), project: "Example.aep", handlers: {
      export_animation: () => operation,
    } });
    await click(byId("export"));
    expect(statusText()).toBe("Choose where to save the exported drawings · 0%");
    expect(byId("export").disabled).toBe(true);
    expect(screen.getByRole("button", { name: "Individual Images" }).disabled).toBe(true);
    const onProgress = events.get("export-progress");
    await act(async () => onProgress({ payload: { operationId: 1, message: "Exporting image 1/4", percent: 16 } }));
    expect(statusText()).toBe("Exporting image 1/4 · 16%");
    expect(screen.getByRole("progressbar").getAttribute("value")).toBe("16");
    expect(screen.queryByRole("button", { name: "Dismiss notification" })).toBeNull();
    await act(async () => onProgress({ payload: { operationId: 1, message: "Importing footage 2/4", percent: 84 } }));
    expect(statusText()).toBe("Importing footage 2/4 · 84%");
    await act(async () => onProgress({ payload: { operationId: 2, message: "Unrelated operation", percent: 95 } }));
    expect(statusText()).toBe("Importing footage 2/4 · 84%");
    await act(async () => complete({ count: 4, sentToAfterEffects: true, importStatus: { status: "complete" } }));
    expect(statusText()).toBe("Imported 4 drawings into Example.aep. · 100%");
    expect(byId("export").disabled).toBe(false);
    expect(invoke).toHaveBeenCalledWith("export_animation", {
      crop: false, importScope: "visibleOnTimeline", importFormat: "imageSequence", operationId: 1,
    });
    await act(async () => onProgress({ payload: { operationId: 1, message: "Late update", percent: 90 } }));
    expect(statusText()).toBe("Imported 4 drawings into Example.aep. · 100%");
    await click(screen.getByRole("button", { name: "Dismiss notification" }));
    expect(byId("status").hidden).toBe(true);
  });

  it.each([
    { status: "deferred", message: "Return to the original project.", urgent: false },
    { status: "error", message: "Could not create composition.", urgent: true },
  ])("does not claim import completion when After Effects reports $status", async ({ status, message, urgent }) => {
    await startDesktop({ document: clip(), project: "Example.aep", handlers: {
      export_animation: () => ({ count: 3, sentToAfterEffects: true, script: "/out/Import into After Effects.jsx", importStatus: { status, message } }),
    } });
    await click(byId("export"));
    expect(statusText()).toContain(message);
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(Boolean(byId("status").querySelector('[role="alert"]'))).toBe(urgent);
  });

  it("reports unsupported files and shows the saved script if the handoff fails", async () => {
    const { events, invoke } = await startDesktop({ document: clip(), project: "Example.aep", handlers: {
      export_animation: () => ({ warnings: [], handoffError: "Permission denied.", script: "/out/Import into After Effects.jsx" }),
    } });
    await act(async () => events.get("clip-drop")({ payload: "/fixtures/Sample.png" }));
    expect(statusText()).toContain("Choose a Clip Studio Paint .clip file.");
    expect(invoke).not.toHaveBeenCalledWith("open_clip", expect.anything());
    await click(byId("export"));
    await vi.waitFor(() => expect(statusText()).toContain("/out/Import into After Effects.jsx"));
    expect(Boolean(byId("status").querySelector('[role="alert"]'))).toBe(true);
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
    await startViewer();
    const file = new File(["fixture"], "Sample.clip");
    Object.defineProperty(byId("file"), "files", { value: [file] });
    await act(async () => fireEvent.change(byId("file")));
    await vi.waitFor(() => expect(byId("picture").src).toBe("blob:preview-1"));
    expect(fetch).toHaveBeenCalledWith("/api/open", {
      method: "POST", body: file, headers: { "X-Aftereffects-Clip-Importer": "fixture-token", "X-Clip-Name": "Sample.clip" },
    });
    expect(fetch).toHaveBeenCalledWith("/api/frame?frame=2&crop=0", {
      headers: { "X-Aftereffects-Clip-Importer": "fixture-token" },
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
  await startDesktop({ document: clip({ cameraSize: [24, 18] }) });
  await vi.waitFor(() => expect(byId("picture")).not.toBeNull());
  const picture = byId("picture");
  Object.defineProperties(picture, { naturalWidth: { value: 32 }, naturalHeight: { value: 24 } });
  await vi.waitFor(() => expect(picture.src).toBe("blob:preview-1"));
  await act(async () => fireEvent.load(picture));
  expect(context.clearRect).toHaveBeenCalledWith(0, 0, 32, 24);
  expect(context.fill).toHaveBeenCalledWith(expect.any(Path2D), "evenodd");
  expect(byId("camera-guide").hidden).toBe(false);
  await click(viewButton("Full Canvas", false));
  await act(async () => fireEvent.load(picture));
  expect(byId("camera-guide").hidden).toBe(true);
});

it("scrubs the frame and uses the camera crop without a fixed output crop", async () => {
  const { invoke } = await startDesktop({ document: clip({ crop: null, cameraSize: [24, 18] }) });
  const picture = byId("picture");
  await act(async () => fireEvent.load(picture));
  expect(byId("camera-guide").hidden).toBe(true);
  await click(viewButton("Camera Crop", false));
  await act(async () => fireEvent.change(byId("scrub"), { target: { value: "5" } }));
  expect(byId("frame-label").textContent).toBe("Frame 5 / 6");
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("render_preview", { frame: 5, cel: null, view: "cameraCrop" }));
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
  await click(play);
  expect(play.getAttribute("aria-label")).toBe("Pause animation");
  await act(async () => { advance(0); advance(125); });
  expect(byId("frame-label").textContent).toBe("Frame 5 / 6");
  await act(async () => advance(250));
  expect(byId("frame-label").textContent).toBe("Frame 2 / 6");
  await click(play);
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
  await vi.waitFor(() => expect(statusText()).toBe("Preview failed"));
  await click(byId("open"));
  await vi.waitFor(() => expect(statusText()).toBe("Cannot open the file picker"));
  await act(async () => events.get("clip-drop")({ payload: "/fixtures/Sample.clip" }));
  expect(statusText()).toBe("Cannot read drawing");

  await change("timeline", "Second cut");
  await vi.waitFor(() => expect(statusText()).toBe("Timeline unavailable"));
  expect(selected("timeline")).toBe("1");

  await click(byId("export"));
  await vi.waitFor(() => expect(statusText()).toBe("Export failed"));
  handlers.export_animation = () => null;
  await click(byId("export"));
  await vi.waitFor(() => expect(byId("status").hidden).toBe(true));
  expect(byId("export").disabled).toBe(false);
});

it("reports an unavailable launch context", async () => {
  await startDesktop({ handlers: { launch_info: () => { throw new Error("Desktop unavailable"); } } });
  expect(statusText()).toBe("Desktop unavailable");
  expect(Boolean(byId("status").querySelector('[role="alert"]'))).toBe(true);
});

it("uses the browser file picker, handles drag feedback, and downloads the export", async () => {
  vi.stubGlobal("__TAURI__", undefined);
  vi.stubGlobal("setTimeout", vi.fn(callback => { callback(); }));
  const file = new File(["fixture"], "Sample.clip");
  const download = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  let opened = false;
  const fetch = vi.fn(async path => {
    switch (path) {
      case "/api/document":
        return { ok: true, json: async () => null };
      case "/api/open":
        if (!opened) {
          opened = true;
          return { ok: false, json: async () => ({ error: "Upload failed" }) };
        }
        return { ok: true, json: async () => clip() };
      case "/api/timeline?id=2":
        return { ok: true, json: async () => clip({ timelineId: 2 }) };
      case "/api/frame?frame=2&crop=0":
      case "/api/export?crop=0&importScope=visibleOnTimeline&importFormat=imageSequence":
        return { ok: true, blob: async () => new Blob() };
      default:
        throw new Error("Unexpected viewer route: " + path);
    }
  });
  vi.stubGlobal("fetch", fetch);
  await startViewer();
  const pick = vi.spyOn(byId("file"), "click").mockImplementation(() => {});
  await click(dropButton());
  expect(pick).toHaveBeenCalledOnce();
  await act(async () => expect(dragEvent("dragover", [file]).defaultPrevented).toBe(true));
  expect(dropzone().classList.contains("border-accent")).toBe(true);
  await act(async () => dragEvent("dragleave", []));
  expect(dropzone().classList.contains("border-accent")).toBe(false);
  const wrongFile = new File(["fixture"], "Sample.png");
  await act(async () => fireEvent.drop(dropzone(), { dataTransfer: { files: [wrongFile] } }));
  expect(statusText()).toContain("Choose a Clip Studio Paint .clip file.");
  await act(async () => fireEvent.drop(dropzone(), { dataTransfer: { files: [file] } }));
  await vi.waitFor(() => expect(statusText()).toBe("Upload failed"));
  await act(async () => dragEvent("drop", [file]));
  await vi.waitFor(() => expect(byId("picture").src).toBe("blob:preview-1"));
  await change("timeline", "Second cut");
  await vi.waitFor(() => expect(selected("timeline")).toBe("2"));
  await vi.waitFor(() => expect(byId("export").disabled).toBe(false));
  expect(fetch).toHaveBeenCalledWith("/api/timeline?id=2", {
    method: "POST", headers: { "X-Aftereffects-Clip-Importer": "" },
  });
  await click(byId("export"));
  await vi.waitFor(() => expect(statusText()).toContain("Export downloaded"));
  expect(download.mock.instances[0].download).toBe("Sample - After Effects Clip Importer.zip");
  expect(screen.queryByText("Import notes")).toBeNull();
  await click(screen.getByRole("button", { name: "Dismiss notification" }));
  expect(byId("status").hidden).toBe(true);
});
