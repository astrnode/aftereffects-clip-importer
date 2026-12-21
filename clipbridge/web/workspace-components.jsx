import React from "react";
import { Button } from "@astrnode/astrui/Button";
import { Image } from "@astrnode/astrui/Image";
import "./workspace-components.css";

export function Panel({ className = "", ...props }) {
  return <section {...props} className={`workspace-panel ${className}`} />;
}

export function Disclosure({ label, children, className = "", ...props }) {
  return (
    <details {...props} className={`workspace-disclosure ${className}`}>
      <summary>{label}</summary>
      <div>{children}</div>
    </details>
  );
}

export function TransparencyPreview({ src, alt, imageProps, overlay, className = "", ...props }) {
  return (
    <div {...props} className={`transparency-preview ${className}`}>
      {src && (
        <Image
          {...imageProps}
          src={src}
          alt={alt}
          className={`transparency-preview-image ${imageProps?.className ?? ""}`}
        />
      )}
      {overlay && <div className="transparency-preview-overlay">{overlay}</div>}
    </div>
  );
}

export function TimelineTrack({ start, end, segments, onSegmentClick, className = "", ...props }) {
  const duration = end - start;
  return (
    <div {...props} className={`timeline-track ${className}`}>
      {duration > 0 && segments.map(segment => {
        const left = Math.max(start, segment.start);
        const right = Math.min(end, segment.end);
        if (right <= left) return null;
        return (
          <Button
            key={segment.id}
            size="xs"
            color={segment.active ? "accent" : "muted"}
            aria-label={segment.description ?? segment.label}
            title={segment.description ?? segment.label}
            aria-pressed={Boolean(segment.active)}
            className="timeline-segment"
            style={{ left: `${(left - start) * 100 / duration}%`, width: `${(right - left) * 100 / duration}%` }}
            onClick={() => onSegmentClick?.(segment)}
          >
            <span>{segment.label}</span>
          </Button>
        );
      })}
    </div>
  );
}
