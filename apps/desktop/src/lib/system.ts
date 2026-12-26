// What differs from one system to the other.

/** The key for commands on the device that shows this page. Every place that wants it takes both. */
export const CTRL = /Macintosh|iPhone|iPad/.test(navigator.userAgent) ? "Cmd" : "Ctrl";

/** The line that installs the newest version, and where to type it. */
export const oneLine = (website: string, system: string) =>
  system === "macos" ? { where: "the Terminal", line: `curl -fsSL ${website}mac | sh` } : { where: "PowerShell", line: `irm ${website}win | iex` };
