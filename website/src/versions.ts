import { execFileSync } from "node:child_process";

// The last version of a platform, read from the repo's tags when the site is built: android-v1.2.0 gives 1.2.0.
export function lastVersion(prefix: string | undefined): string | undefined {
  if (!prefix) return undefined;
  try {
    const tags = execFileSync("git", ["tag", "--list", `${prefix}*`, "--sort=-v:refname"], { encoding: "utf8" });
    return tags.split("\n")[0]?.trim().slice(prefix.length) || undefined;
  } catch {
    // Built outside a clone of the repo: no version to show.
    return undefined;
  }
}
