import { useState } from "react";
import { api, useSnapshot, useUpdate } from "../api";

const errText = (e: unknown) => String(e).replace(/^Error:\s*/, "");

/** Settings → Updates. */
export function UpdateSection({ toast }: { toast: (m: string) => void }) {
  const update = useUpdate();
  const snap = useSnapshot();
  const [busy, setBusy] = useState<"check" | "install" | null>(null);
  if (!update) return null;

  const check = async () => {
    setBusy("check");
    try {
      const s = await api.updateCheck();
      if (!s.available) toast("You're up to date");
    } catch (e) {
      toast(`Couldn't check for updates: ${errText(e)}`);
    } finally {
      setBusy(null);
    }
  };

  // On success the app restarts, so there is nothing to reset.
  const install = async () => {
    setBusy("install");
    try {
      await api.updateInstall();
    } catch (e) {
      toast(`Couldn't update: ${errText(e)}`);
      setBusy(null);
    }
  };

  const running = snap && snap.phase !== "idle";

  return (
    <section className="section">
      <h2 className="section-title">Updates</h2>
      <div className="group">
        <div className="row">
          <div className="label">
            <span>{update.available ? `Version ${update.available} is available` : `Version ${update.version}`}</span>
            <small>
              {update.available
                ? `You have ${update.version}.${running ? " Updating ends the block that's running." : ""}`
                : "Pomo Island checks for new versions while it's running."}
            </small>
          </div>
          {update.available ? (
            <button className="btn primary" onClick={install} disabled={busy !== null}>
              {busy === "install" ? "Updating…" : "Update and restart"}
            </button>
          ) : (
            <button className="btn" onClick={check} disabled={busy !== null}>
              {busy === "check" ? "Checking…" : "Check for updates"}
            </button>
          )}
        </div>
      </div>
    </section>
  );
}
