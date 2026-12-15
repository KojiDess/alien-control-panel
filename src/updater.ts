// Signed auto-update from the GitHub releases (latest.json). Nothing installs without the user's OK.
const inTauri = "__TAURI_INTERNALS__" in window;

export interface Available {
  version: string;
  current: string;
  notes: string;
  install: (onProgress: (done: number, total: number | null) => void) => Promise<void>;
}

export async function appVersion(): Promise<string> {
  if (!inTauri) return "0.1.1";
  const { getVersion } = await import("@tauri-apps/api/app");
  return getVersion();
}

export async function checkForUpdate(): Promise<Available | null> {
  if (!inTauri) return mockCheck();
  const { check } = await import("@tauri-apps/plugin-updater");
  const update = await check();
  if (!update) return null;
  return {
    version: update.version,
    current: update.currentVersion,
    notes: update.body ?? "",
    install: async (onProgress) => {
      let total: number | null = null;
      let done = 0;
      await update.download((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? null;
        if (e.event === "Progress") done += e.data.chunkLength;
        onProgress(done, total);
      });
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("prepare_update"); // fans back to BIOS, AWCC and Turbo restored
      try {
        await update.install(); // the installer closes and reopens the app
      } catch (err) {
        const { relaunch } = await import("@tauri-apps/plugin-process");
        await relaunch(); // the engine was already stopped, so start fresh
        throw err;
      }
    },
  };
}

// Browser preview: add ?update to the URL to see the popup.
function mockCheck(): Available | null {
  if (!location.search.includes("update")) return null;
  return {
    version: "0.2.0",
    current: "0.1.1",
    notes: "- Light maps for the m17 R5 and x15 R2\n- Fan curves can follow the hotter of CPU and GPU\n- Fixed a crash when a Steam library drive is missing",
    install: async (onProgress) => {
      const total = 2_070_553;
      for (let done = 0; done < total; done += 180_000) {
        onProgress(done, total);
        await new Promise((r) => setTimeout(r, 120));
      }
      onProgress(total, total);
    },
  };
}
