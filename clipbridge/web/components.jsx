import React from "react";
import { Button } from "@astrnode/astrui/Button";
import { ButtonGroup } from "@astrnode/astrui/ButtonGroup";
import { Checkbox } from "@astrnode/astrui/Checkbox";
import { Divider } from "@astrnode/astrui/Divider";
import { Drawer } from "@astrnode/astrui/Drawer";
import { FileDropzone } from "@astrnode/astrui/FileDropzone";
import { Notification } from "@astrnode/astrui/Notification";
import { Select } from "@astrnode/astrui/Select";
import { Slider } from "@astrnode/astrui/Slider";
import { Tooltip } from "@astrnode/astrui/Tooltip";
import { Panel, TimelineTrack, TransparencyPreview } from "./workspace-components.jsx";
import panelRightIcon from "./panel-right.svg";
import dropdownChevron from "./dropdown-chevron.svg";
import imageSequencePreview from "./image-sequence-tooltip.png";
import individualImagesPreview from "./individual-images-tooltip.png";

const importScopes = [
  {
    value: "visibleOnTimeline",
    label: "Visible on Timeline",
    description: "Includes visible artwork and cels used anywhere in the selected timeline.",
  },
  {
    value: "everything",
    label: "Everything",
    description: "Includes hidden artwork and cels that aren’t assigned to the timeline.",
  },
];

const importFormats = [
  {
    value: "imageSequence",
    label: "Image Sequence",
    preview: imageSequencePreview,
    description: "Import each animated layer as an image sequence, with exposure timing preserved using time remapping.",
  },
  {
    value: "individualImages",
    label: "Individual Images",
    preview: individualImagesPreview,
    description: "Import drawings as separate images in a precomp instead of a single image sequence.",
  },
];

function Titlebar({ macTitlebar, clip, busy, view, views, settingsOpen, toggleSettings, actions }) {
  return (
    <header className={macTitlebar ? "topbar topbar-macos" : "topbar"} aria-label="After Effects Clip Importer">
      <div className="toolbar-start" data-tauri-drag-region={macTitlebar ? true : undefined}>
        <Button id="open" size="sm" variant="outlined" aria-label="Open .clip" disabled={busy} onClick={actions.chooseFile}>
          <span className="open-label">Open .clip</span><span className="open-compact" aria-hidden="true">+</span>
        </Button>
      </div>
      <ButtonGroup className="segmented-control toolbar-views" aria-label="View">
        {views.map(({ value, label, isDisabled }) => (
          <Button key={value} size="sm" variant="text" aria-pressed={Boolean(clip) && view === value}
            disabled={busy || !clip || isDisabled} onClick={() => actions.selectView(value)}>
            {label}
          </Button>
        ))}
      </ButtonGroup>
      <div className="toolbar-end" data-tauri-drag-region={macTitlebar ? true : undefined}>
        <Button className="settings-toggle" size="icon" variant="text" aria-label={settingsOpen ? "Hide settings" : "Show settings"}
          aria-controls="import-settings" aria-expanded={settingsOpen} disabled={!clip} onClick={toggleSettings}>
          <img src={panelRightIcon} alt="" width="20" height="20" />
        </Button>
      </div>
    </header>
  );
}

function ImportOptions({ id, label, options, value: selected, disabled, expanded, placement, illustrated, onSelect }) {
  const groupClassName = "segmented-control import-options" + (illustrated ? " import-options-illustrated" : "");
  return (
    <>
      <div className="import-option-label" id={id}>{label}</div>
      <ButtonGroup className={groupClassName} aria-labelledby={id}>
        {options.map(({ value, label, preview, description }) => (
          <Tooltip key={value} inline placement={placement} className="settings-tooltip" disabled={disabled || !expanded}
            title={
              <>
                {preview && (
                  <span className="import-format-preview" data-format={value}>
                    <img src={preview} alt="" decoding="sync" />
                  </span>
                )}
                <span className="settings-tooltip-description">{description}</span>
              </>
            }>
            <Button size="sm" variant="text" aria-pressed={selected === value} disabled={disabled}
              onClick={() => onSelect(value)}>
              {label}
            </Button>
          </Tooltip>
        ))}
      </ButtonGroup>
    </>
  );
}

function ImportSettings({ clip, project, busy, importScope, importFormat, expanded, actions }) {
  const [wide, setWide] = React.useState(() => window.innerWidth > 600);
  React.useEffect(() => {
    const updateWidth = () => setWide(window.innerWidth > 600);
    window.addEventListener("resize", updateWidth);
    return () => window.removeEventListener("resize", updateWidth);
  }, []);

  const timelines = clip?.timelines.length ? clip.timelines : [{ id: clip?.timelineId, name: clip?.timeline }];
  const timelineOptions = timelines.map(({ id, name }) => ({ value: String(id), label: name }));
  const filename = clip && `${clip.name}.clip`;
  return (
    <Drawer id="import-settings" as="aside" side="right" mode="inline" expanded={expanded} hidden={!expanded}
      className="import-settings" aria-labelledby="settings-title">
      <header className="settings-header"><h2 id="settings-title">Settings</h2></header>
      <div className="settings-content astrui-scrollbar">
        {clip && (
          <section className="file-info" aria-labelledby="current-file-title">
            <header className="file-info-row">
              <h3 id="current-file-title">Current file</h3>
              <span id="document-name" title={filename}>{filename}</span>
            </header>
            <dl id="document-specs">
              <div className="file-info-row"><dt>Canvas resolution</dt><dd>{clip.canvas.join(" × ")} px</dd></div>
              <div className="file-info-row"><dt>Frame rate</dt><dd>{clip.fps} fps</dd></div>
              <div className="file-info-row"><dt>Frame count</dt><dd>{clip.end - clip.start} frames</dd></div>
              {clip.cameraSize && (
                <div className="file-info-row"><dt>Camera resolution</dt><dd>{clip.cameraSize.join(" × ")} px</dd></div>
              )}
            </dl>
            <div className="settings-timeline">
              <label htmlFor="timeline">Timeline</label>
              <div className="timeline-field">
                <Select
                  inputId="timeline" name="timeline" value={timelineOptions.find(option => option.value === String(clip.timelineId))}
                  options={timelineOptions} menuPlacement="auto" isDisabled={busy} isSearchable={false} classNamePrefix="timeline-select"
                  components={{ DropdownIndicator: TimelineIndicator }}
                  onChange={option => actions.selectTimeline(option.value)}
                />
              </div>
            </div>
          </section>
        )}
        <section className="import-settings-section" aria-labelledby="import-options-title">
          <h3 id="import-options-title">Import settings</h3>
          <ImportOptions id="import-scope-label" label="Artwork to import" options={importScopes} value={importScope}
            disabled={busy} expanded={expanded} placement={wide ? "left" : "bottom"} onSelect={actions.selectImportScope} />
          <ImportOptions id="import-format-label" label="Import frames as" options={importFormats} value={importFormat}
            disabled={busy} expanded={expanded} placement={wide ? "left-start" : "bottom"} illustrated onSelect={actions.selectImportFormat} />
        </section>
      </div>
      <footer className="settings-footer">
        <span id="import-target" hidden={!project}>{project && "After Effects project · " + project}</span>
        <Button id="export" color="accent" disabled={busy || !clip} onClick={actions.exportAnimation}>
          {project ? "Import as Comp" : "Export to After Effects"}
        </Button>
      </footer>
    </Drawer>
  );
}

function TimelineIndicator({ innerProps }) {
  return (
    <div className="timeline-arrow" {...innerProps}>
      <img src={dropdownChevron} alt="" width="12" height="8" />
    </div>
  );
}

export function Viewer({
  clip, busy, project, dragging, message, view, views, frame,
  hiddenTracks, playing, previewURL, camera, importScope, importFormat, macTitlebar, actions,
}) {
  const [settingsExpanded, setSettingsExpanded] = React.useState(true);
  const settingsOpen = Boolean(clip) && settingsExpanded;
  return (
    <>
      <Titlebar macTitlebar={macTitlebar} clip={clip} busy={busy} view={view} views={views}
        settingsOpen={settingsOpen} toggleSettings={() => setSettingsExpanded(open => !open)} actions={actions} />
      <input id="file" type="file" accept=".clip" hidden onChange={event => {
        actions.load(event.currentTarget.files[0]);
        event.currentTarget.value = "";
      }} />
      <div className="viewer-body">
        <div className="viewer-workspace">
          <main className="astrui-scrollbar">
            {!clip ? (
              <section id="drop" aria-label="Open a Clip Studio Paint file">
                <FileDropzone
                  accept=".clip"
                  disabled={busy}
                  dragging={dragging}
                  onBrowse={actions.chooseFile}
                  onFiles={actions.dropFiles}
                  onRejected={actions.rejectFiles}
                >
                  <strong>Drop a .clip file or choose a file</strong>
                  <span>Preview the animation and export its drawings and timing.</span>
                </FileDropzone>
              </section>
            ) : (
              <section id="workspace">
                <Panel className="monitor" aria-label="Animation preview">
                  <div className="preview-area">
                    <TransparencyPreview
                      src={previewURL || ""}
                      alt="CLIP animation frame"
                      className="preview-image"
                      imageProps={{ id: "picture", onLoad: actions.drawCameraGuide }}
                      overlay={<canvas id="camera-guide" aria-hidden="true" hidden={!camera} />}
                    />
                    {dragging && (
                      <div className="preview-drop-notice">
                        <Notification title="Drop a .clip file to open it." />
                      </div>
                    )}
                  </div>
                </Panel>

                <Panel className="timeline-panel" aria-labelledby="exposures-title">
                  <div className="timeline-header">
                    <h2 id="exposures-title">Exposures</h2>
                    <Checkbox id="hidden-tracks" size="small" checked={hiddenTracks} label="Show hidden folders" onChange={(_, checked) => actions.showHiddenTracks(checked)} />
                  </div>
                  <Divider />
                  <div id="tracks" className="astrui-scrollbar">
                    {clip.tracks.filter(track => track.kind === "animation" && (track.visible || hiddenTracks)).map(track => (
                      <div key={track.id} className="track">
                        <span className={track.visible ? "track-name" : "track-name track-name-hidden"} title={track.name}>{track.name}</span>
                        <TimelineTrack
                          aria-label={track.name + " exposures"}
                          start={clip.start}
                          end={clip.end}
                          segments={track.exposures.map(exposure => {
                            const cel = track.cels.find(cel => cel.id === exposure.cel);
                            return {
                              id: exposure.start,
                              start: exposure.start,
                              end: exposure.end,
                              label: cel.name,
                              description: `${track.name} ${cel.name} · frames ${exposure.start}–${exposure.end - 1} · ${exposure.end - exposure.start} frames`,
                              active: frame >= exposure.start && frame < exposure.end,
                            };
                          })}
                          onSegmentClick={segment => actions.scrub(segment.start)}
                        />
                      </div>
                    ))}
                  </div>
                </Panel>
              </section>
            )}
          </main>
          <footer className="bottom-bar" hidden={!clip && !message.text}>
            <div id="status" hidden={!message.text}>
              {message.text && (
                <Notification
                  title={message.percent == null ? message.text : `${message.text} · ${message.percent}%`}
                  urgent={message.error}
                  onDismiss={message.percent != null && message.percent < 100 ? undefined : actions.dismissMessage}
                >
                  {message.percent != null && <progress className="import-progress" max={100} value={message.percent} aria-label="Import or export progress" />}
                </Notification>
              )}
            </div>
            {clip && (
              <div className="transport">
                <Button id="play" size="icon" variant="outlined" aria-label={playing ? "Pause animation" : "Play animation"} onClick={actions.playback}>
                  {playing ? "Ⅱ" : "▶︎"}
                </Button>
                <div className="scrubber">
                  <Slider id="scrub" aria-label="Timeline playhead" min={clip.start} max={clip.end - 1} value={frame} onChange={event => actions.scrub(Number(event.currentTarget.value))} />
                </div>
                <output id="frame-label">{`Frame ${frame} / ${clip.end - 1}`}</output>
              </div>
            )}
          </footer>
        </div>
        <ImportSettings clip={clip} project={project} busy={busy} importScope={importScope}
          importFormat={importFormat} expanded={settingsOpen} actions={actions} />
      </div>
    </>
  );
}
