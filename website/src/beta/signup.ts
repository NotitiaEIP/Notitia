// What the beta form asks and how an answer is checked. The page and whatever will send the e-mail both read this file:
// a visitor can post anything, so the check in the browser is never the last one.

export const DEVICES = ["Android", "iPhone", "Windows", "Linux", "Mac"] as const;
export type Device = (typeof DEVICES)[number];

export interface Signup {
  email: string;
  job: string;
  devices: Device[];
}

export type Field = "email" | "job" | "devices" | "consent";
export type Errors = Partial<Record<Field, string>>;

// Left empty by people, who never see it; filled by the programs that fill every field.
export const TRAP = "website";

const EMAIL_LENGTH = 254;
const JOB_LENGTH = 120;
const PHONES: Device[] = ["Android", "iPhone"];

// One line, whatever was pasted: the job ends up in the subject of an e-mail.
const line = (value: unknown) => (typeof value === "string" ? value.replace(/\s+/g, " ").trim() : "");

export function readSignup(form: FormData): { signup?: Signup; errors: Errors } {
  const email = line(form.get("email"));
  const job = line(form.get("job"));
  const chosen = form.getAll("devices");
  const devices = DEVICES.filter((device) => chosen.includes(device));
  const errors: Errors = {};

  if (!email) errors.email = "Indiquez votre adresse e-mail.";
  else if (email.length > EMAIL_LENGTH || !/^[^\s@<>"]+@[^\s@<>"]+\.[^\s@<>"]{2,}$/.test(email))
    errors.email = "Cette adresse semble incomplète. Exemple\u00a0: prenom@exemple.fr";
  if (!job) errors.job = "Indiquez votre métier.";
  else if (job.length > JOB_LENGTH) errors.job = `Écrivez votre métier en ${JOB_LENGTH} caractères au plus.`;
  if (!devices.length) errors.devices = "Choisissez au moins un appareil.";
  if (!form.get("consent")) errors.consent = "Cochez cette case pour que nous puissions vous inviter.";

  return Object.keys(errors).length ? { errors } : { signup: { email, job, devices }, errors };
}

export const isTrapped = (form: FormData) => line(form.get(TRAP)) !== "";

export const list = (items: readonly string[]) =>
  new Intl.ListFormat("fr", { type: "conjunction" }).format(items);

// The phones open first: someone with a computer only waits for the next step of the beta.
export const invitedWhen = (devices: Device[]) =>
  devices.some((device) => PHONES.includes(device)) ? "En février, à l’ouverture" : "Quand la bêta ouvrira sur ordinateur";
