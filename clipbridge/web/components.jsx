import React from "react";
import { AppBar } from "@astrnode/astrui/AppBar";
import { AppLogo } from "@astrnode/astrui/AppLogo";
import { Button } from "@astrnode/astrui/Button";
import { Checkbox } from "@astrnode/astrui/Checkbox";
import { Disclosure } from "@astrnode/astrui/Disclosure";
import { Divider } from "@astrnode/astrui/Divider";
import { FileDropzone } from "@astrnode/astrui/FileDropzone";
import { Notification } from "@astrnode/astrui/Notification";
import { Panel } from "@astrnode/astrui/Panel";
import { Select } from "@astrnode/astrui/Select";
import { Slider } from "@astrnode/astrui/Slider";
import { TimelineTrack } from "@astrnode/astrui/TimelineTrack";
import { TransparencyPreview } from "@astrnode/astrui/TransparencyPreview";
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
  clip, busy, project, dragging, message, view, views, folders, folderId, frame,
  selectedCel, hiddenTracks, warnings, playing, previewURL, camera, actions,
}) {
  const options = items => items.map(item => ({ value: String(item.id), label: item.name }));
  const timelines = clip?.timelines.length ? clip.timelines : [{ id: clip?.timelineId, name: clip?.timeline }];
  const selectedTrack = folders.find(track => String(track.id) === folderId);
  return (
    <>
      <AppBar
        className="topbar"
        brand={<><AppLogo src={logo} alt="" /><strong>Clip Bridge</strong></>}
        actions={
          <div className="actions">
            <Button id="open" variant="outlined" disabled={busy} onClick={actions.chooseFile}>Open .clip</Button>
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
      <main>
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
                  style={{ maxHeight: "min(54vh, 660px)" }}
                  imageProps={{ id: "picture", onLoad: actions.drawCameraGuide }}
                  overlay={<canvas id="camera-guide" aria-hidden="true" hidden={!camera} />}
                />
                {dragging && (
                  <div className="preview-drop-notice">
                    <Notification title="Drop a .clip file to open it." />
                  </div>
                )}
              </div>
              <Divider />
              <div className="transport">
                <Button id="play" size="icon" variant="outlined" aria-label={playing ? "Pause animation" : "Play animation"} onClick={actions.playback}>
                  {playing ? "Ⅱ" : "▶︎"}
                </Button>
                <div className="scrubber">
                  <Slider id="scrub" aria-label="Timeline playhead" min={clip.start} max={clip.end - 1} value={frame} onChange={event => actions.scrub(Number(event.currentTarget.value))} />
                </div>
                <output id="frame-label">{selectedCel ? "Drawing " + selectedCel.name : `Frame ${frame} / ${clip.end - 1}`}</output>
              </div>
            </Panel>

            <Panel className="inspector" aria-labelledby="drawings-title">
              <h2 id="drawings-title">Drawings</h2>
              <Choice id="folder" label="Folder" options={options(folders)} value={folderId} disabled={!folders.length} onChange={actions.selectFolder} />
              <div id="drawings">
                {(selectedTrack?.cels || []).map(cel => (
                  <Button
                    key={cel.id}
                    size="sm"
                    color={selectedCel?.id === cel.id ? "accent" : "primary"}
                    aria-pressed={selectedCel?.id === cel.id}
                    title={selectedTrack.name + " · " + cel.name}
                    onClick={() => actions.selectCel(cel)}
                  >
                    <span className="drawing-name">{cel.name}</span>
                  </Button>
                ))}
              </div>
              {selectedCel && <Button id="back-to-frame" variant="outlined" onClick={() => actions.seek(frame)}>Back to frame</Button>}
              <Disclosure id="warnings" label="Import notes" hidden={!warnings.length}>
                <ul>{warnings.map((warning, index) => <li key={index}>{warning}</li>)}</ul>
              </Disclosure>
            </Panel>

            <Panel className="timeline-panel" aria-labelledby="exposures-title">
              <div className="timeline-header">
                <h2 id="exposures-title">Exposures</h2>
                <Checkbox id="hidden-tracks" size="small" checked={hiddenTracks} label="Show hidden folders" onChange={(_, checked) => actions.showHiddenTracks(checked)} />
              </div>
              <Divider />
              <div id="tracks">
                {clip.tracks.filter(track => track.kind === "animation" && (track.visible || hiddenTracks)).map(track => (
                  <div key={track.id} className="track">
                    <Button variant="outlined" color={track.visible ? "primary" : "muted"} disabled={!track.cels.length} onClick={() => actions.chooseTrack(track.id)}>
                      <span className="track-name">{track.name}</span>
                    </Button>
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
                          active: !selectedCel && frame >= exposure.start && frame < exposure.end,
                        };
                      })}
                      onSegmentClick={segment => actions.selectExposure(track.id, segment.start)}
                    />
                  </div>
                ))}
              </div>
            </Panel>
          </section>
        )}
        <div id="status" hidden={!message.text}>
          {message.text && <Notification title={message.text} urgent={message.error} onDismiss={actions.dismissMessage} />}
        </div>
      </main>
    </>
  );
}
