// The site's motion with Motion (MIT): springs under the pointer and the finger, and sections that come up as they
// reach the window. Nothing moves for a visitor who asked for less motion.

// The mini animate hands every animation to the browser (Web Animations): a few kilobytes instead of a whole engine.
import { hover, inView, press, spring } from "motion";
import { animate } from "motion/mini";

// Lively without bouncing about: a button settles with one small overshoot.
const SPRING = { type: spring, stiffness: 420, damping: 26 };
// Pressing is firmer and quicker than hovering, as under a real key.
const PRESS = { type: spring, stiffness: 700, damping: 34 };
const EASE_OUT = [0.23, 1, 0.32, 1];

// How much each control grows under the pointer: the smaller it is, the more it may grow.
const grown = (element) => (element.matches(".scheme-toggle") ? 1.08 : element.matches(".compact") ? 1.04 : 1.03);
const icon = (toggle) => toggle.querySelector(document.documentElement.dataset.scheme === "dark" ? ".sun" : ".moon");

if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
  const pointed = new WeakSet();

  hover(".button, .scheme-toggle", (element) => {
    if (element.dataset.fx) return;
    pointed.add(element);
    animate(element, { scale: grown(element) }, SPRING);
    if (element.matches(".scheme-toggle")) animate(icon(element), { rotate: "-18deg" }, SPRING);
    return () => {
      pointed.delete(element);
      animate(element, { scale: 1 }, SPRING);
      if (element.matches(".scheme-toggle")) animate(icon(element), { rotate: "0deg" }, SPRING);
    };
  });

  press(".button, .scheme-toggle", (element) => {
    if (element.dataset.fx) return;
    animate(element, { scale: 0.94 }, PRESS);
    return () => animate(element, { scale: pointed.has(element) ? grown(element) : 1 }, SPRING);
  });

  // The new icon of the dark mode button turns in as the page changes colour.
  document.addEventListener("schemechange", () => {
    const toggle = document.querySelector(".scheme-toggle");
    if (toggle) animate(icon(toggle), { rotate: ["-90deg", "0deg"], scale: [0.4, 1], opacity: [0, 1] }, SPRING);
  });

  // The chevron of a « … › » link leans the way the link leads.
  hover(".more", (link) => {
    if (link.dataset.fx) return;
    const chevron = link.querySelector("[aria-hidden]");
    if (!chevron) return;
    animate(chevron, { translate: "4px 0" }, SPRING);
    return () => animate(chevron, { translate: "0 0" }, SPRING);
  });

  // Only what is still below the window waits for it: what the visitor already sees never blinks, and without this
  // script everything is simply there.
  const waiting = [...document.querySelectorAll("[data-reveal]")].filter(
    (element) => element.getBoundingClientRect().top > innerHeight,
  );
  for (const element of waiting) {
    element.style.opacity = "0";
    element.style.translate = "0 24px";
  }
  inView(
    waiting,
    (element) => {
      // Cards of one row come up one after the other.
      const order = [...element.parentElement.children].filter((child) => child.hasAttribute("data-reveal")).indexOf(element);
      animate(
        element,
        { opacity: [0, 1], translate: ["0 24px", "0 0"] },
        { duration: 0.7, delay: Math.max(order, 0) * 0.08, ease: EASE_OUT },
      );
    },
    { amount: 0.2 },
  );
}
