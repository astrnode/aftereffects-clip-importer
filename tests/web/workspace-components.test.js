import React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Disclosure, Panel, TimelineTrack, TransparencyPreview } from "../../clipbridge/web/workspace-components.jsx";

afterEach(cleanup);

it("forwards panel and disclosure attributes", () => {
  render(React.createElement(Panel, { "aria-label": "Workspace", className: "example-panel" },
    React.createElement(Disclosure, { label: "Details", open: true }, "Frame details"),
  ));
  expect(screen.getByRole("region", { name: "Workspace" }).classList.contains("example-panel")).toBe(true);
  expect(screen.getByText("Details").parentElement.open).toBe(true);
  expect(screen.getByText("Frame details")).toBeTruthy();
});

it("renders a preview and forwards its image and overlay properties", () => {
  const onLoad = vi.fn();
  const { rerender } = render(React.createElement(TransparencyPreview, {
    src: "/drawing.png", alt: "Drawing", imageProps: { onLoad, className: "example-image" },
    overlay: React.createElement("canvas", { "data-testid": "guide" }),
  }));
  const image = screen.getByRole("img", { name: "Drawing" });
  expect(image.getAttribute("src")).toBe("/drawing.png");
  expect(image.classList.contains("example-image")).toBe(true);
  fireEvent.load(image);
  expect(onLoad).toHaveBeenCalledOnce();
  expect(screen.getByTestId("guide")).toBeTruthy();
  rerender(React.createElement(TransparencyPreview, { src: "", alt: "Drawing" }));
  expect(screen.queryByRole("img")).toBeNull();
  expect(screen.queryByTestId("guide")).toBeNull();
});

it("clips clickable timeline segments to the input range", () => {
  const onSegmentClick = vi.fn();
  const first = { id: 1, label: "First", start: 0, end: 5, active: true };
  const second = { id: 2, label: "Second", start: 5, end: 12, description: "Second segment" };
  const outside = { id: 3, label: "Outside", start: 15, end: 20 };
  const { rerender } = render(React.createElement(TimelineTrack, {
    start: 1, end: 11, segments: [first, second, outside], onSegmentClick,
  }));
  const a = screen.getByRole("button", { name: "First" });
  const b = screen.getByRole("button", { name: "Second segment" });
  expect(a.style.left).toBe("0%");
  expect(a.style.width).toBe("40%");
  expect(a.getAttribute("aria-pressed")).toBe("true");
  expect(b.style.left).toBe("40%");
  expect(b.style.width).toBe("60%");
  expect(screen.queryByRole("button", { name: "Outside" })).toBeNull();
  fireEvent.click(b);
  expect(onSegmentClick).toHaveBeenCalledWith(second);
  rerender(React.createElement(TimelineTrack, { start: 1, end: 1, segments: [first] }));
  expect(screen.queryByRole("button")).toBeNull();
});
