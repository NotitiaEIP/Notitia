// What the pages give that changes without them changing: where to sign up, whom to write to, until when, where to
// download.

// Tally (Belgium) holds the sign-ups until the school's VPS can.
export const betaForm = "https://tally.so/r/Vp5XLg";
export const contact = "notitia.contact@proton.me";
export const betaDataUntil = "30 avril 2027";

// Who answers for the site, as the French law on online publishing (LCEN) asks.
export const publisher = "L’équipe Notitia, projet EIP d’Epitech Nice, promotion 2028";
export const director = "Alexandre Leroux-Dragoni";
export const policyUpdated = "12 décembre 2026";

export interface Download {
  // What the page matches with the visitor's device, to put that card first.
  system: "android" | "iphone" | "windows" | "linux" | "mac";
  name: string;
  channel: string;
  // The prefix of this platform's tags, which give the last version; none while it has no release.
  tag?: string;
  // Empty until the version is out: the card then says « Bientôt ».
  url: string;
}

export const downloads: Download[] = [
  { system: "android", name: "Android", channel: "Test fermé du Play Store", tag: "android-v", url: "" },
  { system: "iphone", name: "iPhone", channel: "TestFlight", tag: "ios-v", url: "" },
  { system: "windows", name: "Windows", channel: "Installeur pour Windows 10 et 11", tag: "desktop-v", url: "" },
  { system: "linux", name: "Linux", channel: "Paquet .deb ou .rpm, ou AppImage", tag: "desktop-v", url: "" },
  { system: "mac", name: "Mac", channel: "L’app Mac", url: "" },
];

// BASE_URL is "/" here and "/Notitia" on GitHub Pages: every link starts from it.
export const home = import.meta.env.BASE_URL.replace(/\/?$/, "/");
