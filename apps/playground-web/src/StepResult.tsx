import { useEffect, useState } from "react";
import { fileUrl, type StepRun } from "./api.ts";

interface Props {
  readonly run: string;
  readonly result: StepRun;
  readonly edited: boolean;
  readonly onKeepSeed: ((seed: number) => void) | undefined;
}

const took = (ms: number): string => {
  const s = ms / 1000;
  if (s < 10) return `${s.toFixed(1)} s`;
  return s < 60 ? `${s.toFixed(0)} s` : `${String(Math.floor(s / 60))} min ${String(Math.round(s % 60))} s`;
};

export function Elapsed() {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => { setSeconds((s) => s + 1); }, 1000);
    return () => { window.clearInterval(timer); };
  }, []);
  return <span className="elapsed">{seconds} s</span>;
}

const labels: Readonly<Record<string, string>> = { png: "PNG", svg: "SVG", mp4: "MP4", pdf: "PDF", txt: "Text", json: "JSON" };
/** Everything the server serves as sound. */
const SOUNDS: readonly string[] = ["mp3", "wav", "flac", "ogg", "m4a", "aac", "aiff"];

export function StepResult({ run, result, edited, onKeepSeed }: Props) {
  if (result.state === "waiting") return <p className="quiet">Waiting its turn</p>;
  if (result.state === "skipped") return <p className="quiet">Not made in this run</p>;
  if (result.state === "cancelled") return <p className="quiet">Stopped</p>;
  if (result.state === "failed") return <p className="failed" role="alert">{result.error}</p>;
  if (result.state === "running")
    return (
      <p className="working">
        <span className="spinner" aria-hidden="true" />
        Working… <Elapsed />
      </p>
    );

  const extension = (name: string): string => name.slice(name.lastIndexOf(".") + 1);
  const file = (ext: string): string | undefined => result.files.find((f) => extension(f) === ext);
  const clip = file("mp4");
  // A clip's own picture is only its last frame.
  const picture = clip === undefined ? (file("svg") ?? file("png")) : undefined;
  const sound = result.files.find((f) => SOUNDS.includes(extension(f)));
  const seed = result.seed_used;
  return (
    <>
      {result.text !== null && <blockquote>{result.text}</blockquote>}
      {clip !== undefined && (
        <video key={`${run}/${clip}`} src={fileUrl(run, clip)} controls autoPlay={result.kind !== "film"} loop={result.kind !== "film"} muted={result.kind !== "film"} playsInline aria-label={`Clip from ${result.id}`} />
      )}
      {picture !== undefined && <img src={fileUrl(run, picture)} alt={`Result of ${result.id}`} />}
      {sound !== undefined && (
        <audio key={`${run}/${sound}`} src={fileUrl(run, sound)} controls preload="metadata" aria-label={`Sound from ${result.id}`} />
      )}
      <p className="about">
        {result.files.map((f) => (
          <a key={f} href={fileUrl(run, f)} target="_blank" rel="noreferrer">
            {f.endsWith(".last.png") ? "Last frame" : (labels[extension(f)] ?? extension(f).toUpperCase())}
          </a>
        ))}
        {result.ms !== null && <span>{result.reused ? "kept from an earlier run" : took(result.ms)}</span>}
        {seed !== null && <span>seed {seed}</span>}
        {seed !== null && onKeepSeed !== undefined && (
          <button type="button" className="link" onClick={() => { onKeepSeed(seed); }}>
            Keep this seed
          </button>
        )}
      </p>
      {edited && <p className="quiet">You’ve changed this step since.</p>}
    </>
  );
}
