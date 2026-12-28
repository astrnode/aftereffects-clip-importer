import React from "react";
import { AppBar } from "@astrnode/astrui/AppBar";
import { AppLogo } from "@astrnode/astrui/AppLogo";
import { Button } from "@astrnode/astrui/Button";
import { ButtonGroup } from "@astrnode/astrui/ButtonGroup";
import { Checkbox } from "@astrnode/astrui/Checkbox";
import { Divider } from "@astrnode/astrui/Divider";
import { Drawer } from "@astrnode/astrui/Drawer";
import { FileDropzone } from "@astrnode/astrui/FileDropzone";
import { Notification } from "@astrnode/astrui/Notification";
import { Select } from "@astrnode/astrui/Select";
import { Slider } from "@astrnode/astrui/Slider";
import { Panel, TimelineTrack, TransparencyPreview } from "./workspace-components.jsx";
import logo from "../../src-tauri/icons/icon.png";

function Choice({ id, label, options, value, disabled, onChange }) {
  return (
    <div className="choice">
      <label htmlFor={id}>{label}</label>
      <Select
        inputId={id}
        name={id}
        options={options}
        value={options.find(option => option.value === String(value)) ?? null}
        isDisabled={disabled}
        isSearchable={false}
        onChange={option => onChange(option.value)}
      />
    </div>
  );
}

export function Viewer({
  clip, busy, project, dragging, message, view, views, frame,
  hiddenTracks, playing, previewURL, camera, importScope, actions,
}) {
  const [settingsOpen, setSettingsOpen] = React.useState(true);
  const options = items => items.map(item => ({ value: String(item.id), label: item.name }));
  const timelines = clip?.timelines.length ? clip.timelines : [{ id: clip?.timelineId, name: clip?.timeline }];
  return (
    <>
      <AppBar
        className="topbar"
        brand={<><AppLogo src={logo} alt="" /><strong>After Effects Clip Importer</strong></>}
        actions={
          <div className="actions">
            <Button id="open" variant="outlined" disabled={busy} onClick={actions.chooseFile}>Open .clip</Button>
            <Button variant="outlined" aria-controls="import-settings" aria-expanded={settingsOpen} onClick={() => setSettingsOpen(!settingsOpen)}>
              Settings
            </Button>
            <Button id="export" color="accent" disabled={busy || !clip} onClick={actions.exportAnimation}>
              {project ? "Import as Comp" : "Export for After Effects"}
            </Button>
          </div>
        }
      >
        {clip && (
          <div className="file-info">
            <strong id="document-name">{clip.name}</strong>
            <span id="document-specs">
              {clip.canvas.join(" × ")} / {clip.fps} fps / {clip.end - clip.start} frames
              {clip.cameraSize && " / " + clip.cameraSize.join(" × ") + " camera"}
            </span>
          </div>
        )}
        <span id="import-target" hidden={!project}>{project && "After Effects project · " + project}</span>
      </AppBar>
      <input id="file" type="file" accept=".clip" hidden onChange={event => {
        actions.load(event.currentTarget.files[0]);
        event.currentTarget.value = "";
      }} />
      <div className="viewer-body">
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
                <div className="monitor-bar">
                  <Choice id="timeline" label="Timeline" options={options(timelines)} value={clip.timelineId} disabled={busy} onChange={actions.selectTimeline} />
                  <Choice id="viewport" label="View" options={views} value={view} disabled={busy} onChange={actions.selectView} />
                </div>
                <Divider />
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
        <Drawer id="import-settings" as="aside" side="right" mode="inline" expanded={settingsOpen} hidden={!settingsOpen} className="import-settings astrui-scrollbar" aria-labelledby="import-settings-title">
          <h2 id="import-settings-title">Import settings</h2>
          <Divider />
          <section className="import-settings-section">
            <div id="import-scope-label">Artwork to import</div>
            <ButtonGroup className="import-scope" aria-labelledby="import-scope-label" aria-describedby="import-scope-description">
              <Button size="sm" variant="text" aria-pressed={importScope === "visibleOnTimeline"} disabled={busy} onClick={() => actions.selectImportScope("visibleOnTimeline")}>
                Visible on Timeline
              </Button>
              <Button size="sm" variant="text" aria-pressed={importScope === "everything"} disabled={busy} onClick={() => actions.selectImportScope("everything")}>
                Everything
              </Button>
            </ButtonGroup>
            <p id="import-scope-description">
              {importScope === "everything"
                ? "Includes hidden artwork and cels that aren’t assigned to the timeline."
                : "Includes visible artwork and cels used anywhere in the selected timeline."}
            </p>
          </section>
        </Drawer>
      </div>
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
    </>
  );
}
