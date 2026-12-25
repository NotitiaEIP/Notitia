// The e-mail the team receives for each request, laid out like the minutes of a meeting. It only writes the message:
// sending it needs a key, which never goes in this repo.
import { list, type Device, type Signup } from "./signup.ts";

export interface Email {
  subject: string;
  // Answering the message writes to the person who signed up.
  replyTo: string;
  html: string;
  text: string;
}

const COMPUTERS: Device[] = ["Windows", "Linux", "Mac"];

const escape = (value: string) =>
  value.replace(/[&<>"']/g, (character) => `&#${character.charCodeAt(0)};`);

const day = (date: Date) =>
  new Intl.DateTimeFormat("fr-FR", { dateStyle: "long", timeStyle: "short", timeZone: "Europe/Paris" }).format(date);

function actions(signup: Signup, eraseBy: string): [task: string, due: string][] {
  const computers = signup.devices.filter((device) => COMPUTERS.includes(device));
  const tasks: [string, string][] = [];
  if (signup.devices.includes("Android")) tasks.push(["L’inviter au test fermé du Play Store", "À l’ouverture"]);
  if (signup.devices.includes("iPhone")) tasks.push(["L’inviter sur TestFlight", "À l’ouverture"]);
  if (computers.length) tasks.push([`Lui écrire quand la bêta ouvre sur ${list(computers)}`, "Plus tard"]);
  tasks.push(["Effacer son adresse", `Au plus tard le ${eraseBy}`]);
  return tasks;
}

export function signupEmail(signup: Signup, received: Date, eraseBy: string): Email {
  const devices = list(signup.devices);
  const facts: [string, string][] = [
    ["E-mail", signup.email],
    ["Métier", signup.job],
    ["Appareils", devices],
    ["Accord", `Donné le ${day(received)}`],
  ];
  const tasks = actions(signup, eraseBy);

  const text = [
    "Nouvelle demande de place dans la bêta",
    "",
    ...facts.map(([name, value]) => `${name} : ${value}`),
    "",
    "Actions",
    ...tasks.map(([task, due]) => `- ${task} (${due})`),
    "",
    "Pour lui écrire, répondez à ce message.",
  ].join("\n");

  return {
    subject: `Bêta : ${signup.job}, ${devices}`,
    replyTo: signup.email,
    html: page(facts, tasks),
    text,
  };
}

const FONT = "font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif";

// Tables and inline styles: many mail apps read nothing else.
function page(facts: [string, string][], tasks: [string, string][]): string {
  const table = (title: string, rows: string[]) => `<h2 style="margin:28px 0 8px;font-size:18px;line-height:24px;font-weight:600">${title}</h2>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="${FONT};color:#0a0a0a">
${rows.join("\n")}
</table>`;
  const row = (left: string, right: string, width: string) => `<tr>
<td width="${width}" style="padding:12px 16px 12px 0;border-top:1px solid #e2e2e2;font-size:15px;line-height:22px;vertical-align:top">${left}</td>
<td style="padding:12px 0;border-top:1px solid #e2e2e2;font-size:15px;line-height:22px;vertical-align:top;word-break:break-word">${right}</td>
</tr>`;
  const quiet = (value: string) => `<span style="color:#5a5a5a">${value}</span>`;

  return `<!doctype html>
<html lang="fr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light">
<title>Nouvelle demande de place dans la bêta</title>
</head>
<body style="margin:0;background:#f4f4f4">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background:#f4f4f4">
<tr><td align="center" style="padding:32px 16px">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="max-width:560px;background:#ffffff;border-radius:28px;color:#0a0a0a;${FONT}">
<tr><td style="padding:32px 28px">
<h1 style="margin:0;font-size:26px;line-height:32px;font-weight:600;letter-spacing:-0.015em">Nouvelle demande de place dans la bêta</h1>
${table("Réponses", facts.map(([name, value]) => row(quiet(name), escape(value), "26%")))}
${table("Actions", tasks.map(([task, due]) => row(escape(task), quiet(escape(due)), "58%")))}
<p style="margin:28px 0 0;font-size:15px;line-height:22px;color:#5a5a5a">Pour lui écrire, répondez à ce message.</p>
</td></tr>
</table>
</td></tr>
</table>
</body>
</html>
`;
}
