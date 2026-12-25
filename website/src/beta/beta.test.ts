import assert from "node:assert/strict";
import { test } from "node:test";
import { signupEmail } from "./email.ts";
import { invitedWhen, isTrapped, readSignup } from "./signup.ts";

function form(answers: Record<string, string | string[]>) {
  const data = new FormData();
  for (const [name, value] of Object.entries(answers)) for (const one of [value].flat()) data.append(name, one);
  return data;
}

const complete = { email: "lea@exemple.fr", job: "Cadre de santé", devices: ["Windows", "Android"], consent: "oui" };
const received = new Date("2026-12-25T17:30:00Z");

test("a complete answer is read, its devices in the order of the form", () => {
  assert.deepEqual(readSignup(form(complete)), {
    signup: { email: "lea@exemple.fr", job: "Cadre de santé", devices: ["Android", "Windows"] },
    errors: {},
  });
});

test("an empty form names every missing answer", () => {
  const { signup, errors } = readSignup(form({}));
  assert.equal(signup, undefined);
  assert.deepEqual(Object.keys(errors), ["email", "job", "devices", "consent"]);
});

test("an address that cannot receive an e-mail is refused", () => {
  for (const email of ["lea", "lea@", "lea@exemple", "lea @exemple.fr", "a@b.fr, c@d.fr", "<lea@exemple.fr>", `${"a".repeat(250)}@b.fr`])
    assert.ok(readSignup(form({ ...complete, email })).errors.email, email);
});

test("a device the form does not offer is ignored", () => {
  assert.ok(readSignup(form({ ...complete, devices: "Minitel" })).errors.devices);
});

test("the hidden field gives away a program", () => {
  assert.equal(isTrapped(form(complete)), false);
  assert.equal(isTrapped(form({ ...complete, website: "https://exemple.fr" })), true);
});

test("the invitation waits for the computers when there is no phone", () => {
  assert.match(invitedWhen(["iPhone", "Mac"]), /février/);
  assert.match(invitedWhen(["Linux"]), /ordinateur/);
});

test("the e-mail gives the answers and one action per invitation", () => {
  const { signup } = readSignup(form({ ...complete, devices: ["Android", "iPhone", "Linux", "Mac"] }));
  const email = signupEmail(signup!, received, "30 avril 2027");
  assert.equal(email.subject, "Bêta : Cadre de santé, Android, iPhone, Linux et Mac");
  assert.equal(email.replyTo, "lea@exemple.fr");
  for (const body of [email.html, email.text])
    for (const part of ["Play Store", "TestFlight", "Linux et Mac", "30 avril 2027", "25 décembre 2026", "18:30"])
      assert.ok(body.includes(part), part);
});

test("what a visitor types stays text, in the page as in the headers", () => {
  const { signup } = readSignup(form({ ...complete, job: '<img src=x onerror="a()">\r\nBcc: all@exemple.fr' }));
  const email = signupEmail(signup!, received, "30 avril 2027");
  assert.ok(!email.html.includes("<img"));
  assert.ok(!/[\r\n]/.test(email.subject));
});
