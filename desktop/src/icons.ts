// A few line icons on a 24-point grid, drawn here: no icon font and no third-party set (docs/DESIGN.md of the Mac
// app: no emoji in the interface). The strings are ours, so setting them as markup is safe.
const paths = {
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.200-4.200"/>',
  sliders: '<path d="M4 7h9M19 7h1M4 17h1M11 17h9"/><circle cx="16" cy="7" r="2.200"/><circle cx="8" cy="17" r="2.200"/>',
  meetings: '<rect x="4" y="4" width="16" height="16" rx="3"/><path d="M8 9h8M8 13h8M8 17h4"/>',
  checks: '<circle cx="12" cy="12" r="8.500"/><path d="m8.500 12.200 2.500 2.500 4.500-5"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a1.500 1.500 0 0 0 1.500 1.400h7A1.500 1.500 0 0 0 17 19l1-12M9 7V4.500h6V7"/>',
  close: '<path d="m6 6 12 12M18 6 6 18"/>',
  alert: '<path d="M12 4 2.800 19.500h18.400L12 4Z"/><path d="M12 10v4.500M12 17.200v.1"/>',
  lock: '<rect x="5" y="10.500" width="14" height="9.500" rx="2.500"/><path d="M8 10.500V8a4 4 0 0 1 8 0v2.500"/>',
  tag: '<path d="M3.500 12.200V4.500h7.700l9.300 9.300a1.500 1.500 0 0 1 0 2.100l-5.600 5.600a1.500 1.500 0 0 1-2.100 0l-9.300-9.300Z"/><circle cx="8" cy="9" r="1.300"/>',
  qr: '<rect x="4" y="4" width="6" height="6" rx="1"/><rect x="14" y="4" width="6" height="6" rx="1"/><rect x="4" y="14" width="6" height="6" rx="1"/><path d="M14 14h2.500v2.500H14zM18.500 18.500H20V20h-1.500zM14 19v1M20 14v1.500"/>',
  wave: '<path d="M4 12v0M8 8v8M12 4v16M16 8v8M20 12v0"/>',
} as const;

export type IconName = keyof typeof paths;

export function icon(name: IconName, size = 18): HTMLSpanElement {
  const span = document.createElement("span");
  span.className = "icon";
  span.setAttribute("aria-hidden", "true");
  span.innerHTML =
    `<svg viewBox="0 0 24 24" width="${size}" height="${size}" fill="none" stroke="currentColor" ` +
    `stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${paths[name]}</svg>`;
  return span;
}
