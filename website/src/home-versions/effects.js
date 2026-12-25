// The effects being tried. Each one takes an element and gives back the function that removes it, so the test page and
// the versions of the home page run the very same code.
import "./effects.css";

export const fine = matchMedia("(hover: hover) and (pointer: fine)");
export const calm = matchMedia("(prefers-reduced-motion: reduce)");

// Numbers on springs: `to` sends them somewhere, `apply` gets them at each image until they rest.
function springs(start, apply, { stiffness = 260, damping = 22 } = {}) {
  const at = [...start];
  const speed = at.map(() => 0);
  let goal = [...start];
  let frame = 0;
  let last = 0;
  function tick(now) {
    let left = Math.min(Math.max(now - last, 0) / 1000, 0.05);
    last = now;
    while (left > 0) {
      const step = Math.min(left, 1 / 240);
      left -= step;
      at.forEach((value, i) => {
        speed[i] += ((goal[i] - value) * stiffness - speed[i] * damping) * step;
        at[i] += speed[i] * step;
      });
    }
    const rest = at.every((value, i) => Math.abs(goal[i] - value) < 0.002 * Math.max(1, Math.abs(goal[i])) && Math.abs(speed[i]) < 0.02);
    if (rest) {
      at.splice(0, at.length, ...goal);
      speed.fill(0);
    }
    apply(at, speed);
    frame = rest ? 0 : requestAnimationFrame(tick);
  }
  const wake = () => {
    if (frame) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  };
  return {
    at,
    to(...next) {
      goal = next;
      wake();
    },
    push(...force) {
      force.forEach((value, i) => (speed[i] += value));
      wake();
    },
    jump(...next) {
      at.splice(0, at.length, ...next);
      goal = next;
      speed.fill(0);
      apply(at, speed);
    },
    stop: () => cancelAnimationFrame(frame),
  };
}

const node = (html) => {
  const holder = document.createElement("template");
  holder.innerHTML = html;
  return holder.content.firstElementChild;
};
const limit = (value, most) => Math.max(-most, Math.min(most, value));

// Everything an effect needs to undo itself: what it added, what it listened to, what the element held.
function setup(element, name, wrap = true) {
  const inside = [...element.childNodes];
  const style = element.getAttribute("style");
  const listening = new AbortController();
  element.dataset.fx = name;
  let label;
  if (wrap) {
    label = node('<span class="fx-label"></span>');
    label.append(...inside);
    element.append(label);
  }
  const on = (type, run, target = element) => target.addEventListener(type, run, { signal: listening.signal, passive: true });
  // On under the pointer, and just the same when the keyboard gets there.
  const active = (run = () => {}) => {
    const set = (state) => (event) => {
      if (event.pointerType === "touch") return;
      element.classList.toggle("is-on", state);
      run(state, event);
    };
    on("pointerenter", set(true));
    on("pointerleave", set(false));
    on("focus", (event) => element.matches(":focus-visible") && set(true)(event));
    on("blur", set(false));
  };
  // The pointer in the element's own coordinates, or its middle when the keyboard is what got there.
  const place = (event) => {
    const box = element.getBoundingClientRect();
    if (event.clientX === undefined) return { box, x: box.width / 2, y: box.height / 2 };
    return { box, x: event.clientX - box.left, y: event.clientY - box.top };
  };
  const undo = () => {
    listening.abort();
    delete element.dataset.fx;
    delete element.dataset.step;
    element.classList.remove("is-on", "is-hit");
    element.replaceChildren(...inside);
    if (style === null) element.removeAttribute("style");
    else element.setAttribute("style", style);
  };
  return { label, on, active, place, undo };
}

// Goes down under the finger and comes back, on one spring.
function pressed(element, on) {
  const size = springs([1], ([scale]) => (element.style.scale = scale), { stiffness: 600, damping: 30 });
  on("pointerdown", () => size.to(0.94));
  for (const type of ["pointerup", "pointercancel", "pointerleave"]) on(type, () => size.to(1));
  return size;
}

// Bars that move with the pointer as they would with a voice, and fall silent with it.
function voices(bars) {
  let loud = 0;
  let frame = 0;
  let last = 0;
  const tick = (now) => {
    loud *= Math.exp(-Math.max(now - last, 0) / 260);
    last = now;
    bars.forEach((bar, i) => {
      const wave = 0.5 + 0.5 * Math.sin(now / (62 + i * 17) + i * 2.1);
      bar.style.transform = `scaleY(${0.12 + Math.min(loud, 1) * (0.25 + 0.63 * wave)})`;
    });
    frame = loud > 0.01 ? requestAnimationFrame(tick) : 0;
  };
  return {
    stir(amount) {
      loud = Math.min(1.4, loud + amount);
      if (frame) return;
      last = performance.now();
      frame = requestAnimationFrame(tick);
    },
    hush: () => (loud = 0.02),
    stop: () => cancelAnimationFrame(frame),
  };
}

export const BUTTONS = {
  ressort: {
    name: "Ressort",
    note: "Celui du site aujourd’hui : il grandit un peu, puis s’enfonce.",
    attach: () => () => {},
  },
  aimant: {
    name: "Aimant",
    note: "Le bouton vient à la rencontre du pointeur avant même qu’il arrive.",
    attach(button) {
      const { label, on, undo } = setup(button, "aimant");
      const pull = springs([0, 0], ([x, y]) => {
        button.style.translate = `${x}px ${y}px`;
        label.style.translate = `${x * 0.35}px ${y * 0.35}px`;
      }, { stiffness: 220, damping: 17 });
      const size = pressed(button, on);
      on("pointermove", (event) => {
        if (event.pointerType === "touch") return;
        const box = button.getBoundingClientRect();
        const x = event.clientX - (box.left - pull.at[0] + box.width / 2);
        const y = event.clientY - (box.top - pull.at[1] + box.height / 2);
        const near = Math.abs(x) < box.width / 2 + 46 && Math.abs(y) < box.height / 2 + 46;
        pull.to(near ? x * 0.24 : 0, near ? y * 0.34 : 0);
      }, window);
      return () => {
        pull.stop();
        size.stop();
        undo();
      };
    },
  },
  encre: {
    name: "Encre",
    note: "L’encre part du point où l’on entre et inverse le bouton. Elle se retire par où l’on sort.",
    attach(button) {
      const { label, active, place, undo } = setup(button, "encre");
      const over = node('<span class="fx-over" aria-hidden="true"></span>');
      over.textContent = label.textContent;
      button.append(over);
      active((state, event) => {
        const { box, x, y } = place(event);
        button.style.setProperty("--x", `${x}px`);
        button.style.setProperty("--y", `${y}px`);
        button.style.setProperty("--reach", `${Math.hypot(Math.max(x, box.width - x), Math.max(y, box.height - y)) + 2}px`);
      });
      return undo;
    },
  },
  touche: {
    name: "Touche",
    note: "Une vraie touche de clavier : elle a une épaisseur, et elle s’enfonce.",
    attach: (button) => setup(button, "touche").undo,
  },
  relais: {
    name: "Relais",
    note: "Les lettres montent une à une et le même mot prend leur place.",
    attach(button) {
      const { label, active, undo } = setup(button, "relais");
      const text = label.textContent.trim();
      const letters = node('<span class="fx-letters" aria-hidden="true"></span>');
      [...text].forEach((letter, i) => {
        const span = document.createElement("span");
        span.textContent = span.dataset.letter = letter;
        span.style.setProperty("--i", i);
        letters.append(span);
      });
      const spoken = node('<span class="fx-hidden"></span>');
      spoken.textContent = text;
      button.append(spoken);
      label.replaceWith(letters);
      active();
      return undo;
    },
  },
  voix: {
    name: "Voix",
    note: "Une petite onde s’anime quand on bouge, et se tait quand on s’arrête.",
    attach(button) {
      const { on, active, undo } = setup(button, "voix");
      const wave = node(`<span class="fx-voice" aria-hidden="true">${"<i></i>".repeat(4)}</span>`);
      button.append(wave);
      const speak = voices([...wave.children]);
      active((state) => state && speak.stir(0.9));
      on("pointermove", (event) => speak.stir(Math.hypot(event.movementX, event.movementY) / 26));
      on("pointerdown", speak.hush);
      return () => {
        speak.stop();
        undo();
      };
    },
  },
  point: {
    name: "Enregistrer",
    note: "Le point de l’enregistrement apparaît. À l’appui, il devient le carré d’arrêt.",
    attach(button) {
      const { on, active, undo } = setup(button, "point");
      button.append(node('<span class="fx-dot" aria-hidden="true"></span>'), node('<span class="fx-ring" aria-hidden="true"></span>'));
      const size = pressed(button, on);
      active();
      on("click", () => {
        button.classList.remove("is-hit");
        void button.offsetWidth;
        button.classList.add("is-hit");
      });
      return () => {
        size.stop();
        undo();
      };
    },
  },
  fleche: {
    name: "Flèche",
    note: "Le mot s’écarte et une flèche montre où l’on va.",
    attach(button) {
      const { on, active, undo } = setup(button, "fleche");
      button.append(node('<svg class="fx-arrow" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 10h13M11 5l5 5-5 5"/></svg>'));
      const size = pressed(button, on);
      active();
      return () => {
        size.stop();
        undo();
      };
    },
  },
  lueur: {
    name: "Lueur",
    note: "Une lumière suit le pointeur sous la surface du bouton.",
    attach(button) {
      const { on, active, place, undo } = setup(button, "lueur");
      const light = (event) => {
        const { x, y } = place(event);
        button.style.setProperty("--x", `${x}px`);
        button.style.setProperty("--y", `${y}px`);
      };
      const size = pressed(button, on);
      active((state, event) => light(event));
      on("pointermove", light);
      return () => {
        size.stop();
        undo();
      };
    },
  },
  bascule: {
    name: "Bascule",
    note: "Le bouton penche en 3D vers le pointeur, et son texte flotte au-dessus.",
    attach(button) {
      const { on, active, place, undo } = setup(button, "bascule");
      const tilt = springs([0, 0, 1], ([x, y, scale]) => {
        button.style.transform = `perspective(420px) rotateX(${x}deg) rotateY(${y}deg) scale(${scale})`;
      }, { stiffness: 240, damping: 15 });
      let held = 1;
      const lean = (event) => {
        if (event.pointerType === "touch") return;
        const { box, x, y } = place(event);
        tilt.to((0.5 - y / box.height) * 34, (x / box.width - 0.5) * 30, held);
      };
      active((state, event) => (state ? lean(event) : tilt.to(0, 0, 1)));
      on("pointermove", lean);
      on("pointerdown", (event) => {
        held = 0.93;
        lean(event);
      });
      on("pointerup", (event) => {
        held = 1;
        lean(event);
      });
      return () => {
        tilt.stop();
        undo();
      };
    },
  },
  gelee: {
    name: "Gelée",
    note: "Il s’étire dans le sens du geste, puis tremble avant de se poser.",
    attach(button) {
      const { on, undo } = setup(button, "gelee");
      const body = springs([0, 0], ([wide, slant]) => {
        button.style.transform = `scale(${1 + wide}, ${1 - wide * 0.9}) skewX(${slant}deg)`;
      }, { stiffness: 320, damping: 9 });
      const stretch = (event, much, most) => {
        if (event.pointerType === "touch") return;
        body.push(limit(Math.abs(event.movementX) * much, most), limit(event.movementX * much * 45, most * 60));
      };
      on("pointerenter", (event) => {
        body.push(0.6, 0);
        stretch(event, 0.12, 1.4);
      });
      on("pointermove", (event) => stretch(event, 0.012, 0.14));
      on("pointerdown", () => body.to(0.09, 0));
      for (const type of ["pointerup", "pointercancel", "pointerleave"]) on(type, () => body.to(0, 0));
      return () => {
        body.stop();
        undo();
      };
    },
  },
  envoi: {
    name: "Envoi",
    note: "Pour le formulaire : il se referme, tourne le temps de l’envoi, puis confirme.",
    // Only for a button that sends: it makes no sense on one that leads to another page.
    sends: true,
    attach(button) {
      const { label, on, undo } = setup(button, "envoi");
      const text = label.textContent;
      button.append(
        node('<svg class="fx-progress" viewBox="0 0 36 36" aria-hidden="true"><circle cx="18" cy="18" r="15.9"/></svg>'),
        node('<svg class="fx-check" viewBox="0 0 20 20" aria-hidden="true"><path d="M4 10.5l4 4 8-9"/></svg>'),
      );
      const wait = (ms) => new Promise((done) => setTimeout(done, ms));
      on("click", async () => {
        if (button.dataset.step) return;
        const width = button.offsetWidth;
        button.style.width = `${width}px`;
        button.style.paddingInline = "0";
        void button.offsetWidth;
        button.dataset.step = "sending";
        button.style.width = `${button.offsetHeight}px`;
        await wait(1500);
        label.textContent = "Envoyé";
        label.style.paddingLeft = "28px";
        button.dataset.step = "done";
        button.style.width = "136px";
        await wait(2200);
        delete button.dataset.step;
        label.textContent = text;
        label.style.paddingLeft = "";
        button.style.width = `${width}px`;
      });
      return undo;
    },
  },
};

export const LINKS = {
  actuel: { name: "Actuel", note: "Le soulignement monte et le chevron avance.", attach: () => () => {} },
  trait: { name: "Trait", note: "La ligne se trace de gauche à droite, puis s’efface dans le même sens.", attach: (link) => setup(link, "trait", false).undo },
  surligneur: { name: "Surligneur", note: "Le soulignement monte et remplit tout le lien.", attach: (link) => setup(link, "surligneur", false).undo },
  chevron: {
    name: "Chevron",
    note: "Le chevron sort à droite, un autre entre par la gauche.",
    attach(link) {
      const { undo } = setup(link, "chevron", false);
      link.querySelector("[aria-hidden]").replaceWith(node('<span class="fx-chevrons" aria-hidden="true"><span>›</span><span>›</span></span>'));
      return undo;
    },
  },
};

const TOUCHED = "a, button, [role='switch'], input, label";

// Follows the pointer with `element`, there only while the mouse is on the page.
function pointer(element, move) {
  const listening = new AbortController();
  const options = { signal: listening.signal, passive: true };
  document.body.append(element);
  addEventListener("pointermove", (event) => {
    if (event.pointerType !== "mouse") return;
    element.classList.add("is-here");
    move(event);
  }, options);
  document.documentElement.addEventListener("pointerleave", () => element.classList.remove("is-here"), options);
  const undo = () => {
    listening.abort();
    element.remove();
  };
  return { options, undo };
}

export const CURSORS = {
  aucun: { name: "Aucun", note: "La flèche du système, seule.", attach: () => () => {} },
  halo: {
    name: "Halo",
    note: "Un anneau suit la flèche, puis épouse le bouton ou le lien qu’elle touche.",
    attach() {
      const ring = node('<span class="fx-pointer fx-halo" aria-hidden="true"></span>');
      const box = springs([0, 0, 34, 34, 17], ([x, y, width, height, radius]) => {
        ring.style.transform = `translate(${x}px, ${y}px)`;
        ring.style.width = `${Math.max(0, width)}px`;
        ring.style.height = `${Math.max(0, height)}px`;
        ring.style.borderRadius = `${Math.max(0, radius)}px`;
      }, { stiffness: 420, damping: 32 });
      let here = false;
      let held;
      let at = [0, 0];
      const follow = () => {
        if (!held?.isConnected) return box.to(at[0] - 17, at[1] - 17, 34, 34, 17);
        const { left, top, width, height } = held.getBoundingClientRect();
        const radius = Math.min(parseFloat(getComputedStyle(held).borderRadius) || 8, height / 2);
        box.to(left - 6, top - 6, width + 12, height + 12, radius + 6);
      };
      const { undo, options } = pointer(ring, (event) => {
        at = [event.clientX, event.clientY];
        held = event.target.closest?.(TOUCHED);
        if (!here) box.jump(at[0] - 17, at[1] - 17, 34, 34, 17);
        here = true;
        follow();
      });
      addEventListener("scroll", () => {
        if (!here) return;
        held = document.elementFromPoint(...at)?.closest(TOUCHED);
        follow();
      }, options);
      return () => {
        box.stop();
        undo();
      };
    },
  },
  goutte: {
    name: "Goutte",
    note: "Une goutte d’encre court après la flèche et s’étire quand elle accélère.",
    attach() {
      const drop = node('<span class="fx-pointer fx-drop" aria-hidden="true"></span>');
      const body = springs([0, 0, 1], ([x, y, size], [across, down]) => {
        const fast = Math.min(Math.hypot(across, down) / 2600, 0.7);
        drop.style.transform = `translate(${x}px, ${y}px) rotate(${Math.atan2(down, across)}rad) scale(${size * (1 + fast)}, ${size * (1 - fast * 0.55)})`;
      }, { stiffness: 190, damping: 19 });
      let here = false;
      const { undo, options } = pointer(drop, (event) => {
        // Smaller over what can be pressed, so it never hides the words.
        const to = [event.clientX + 16, event.clientY + 20, event.target.closest?.(TOUCHED) ? 0.35 : 1];
        if (!here) body.jump(...to);
        here = true;
        body.to(...to);
      });
      addEventListener("pointerdown", () => body.push(0, 0, 22), options);
      return () => {
        body.stop();
        undo();
      };
    },
  },
  trait: {
    name: "Trait",
    note: "La flèche laisse un trait de plume, fin quand on va vite, qui sèche en une demi-seconde.",
    attach() {
      const LIFE = 520;
      const canvas = node('<canvas class="fx-pointer fx-trail" aria-hidden="true"></canvas>');
      const context = canvas.getContext("2d");
      let points = [];
      let frame = 0;
      const tick = () => {
        const now = performance.now();
        const ratio = Math.min(devicePixelRatio, 2);
        const [width, height] = [Math.round(innerWidth * ratio), Math.round(innerHeight * ratio)];
        if (canvas.width !== width || canvas.height !== height) {
          canvas.width = width;
          canvas.height = height;
        }
        context.setTransform(ratio, 0, 0, ratio, 0, 0);
        context.clearRect(0, 0, innerWidth, innerHeight);
        points = points.filter((point) => now - point.time < LIFE);
        context.strokeStyle = getComputedStyle(document.documentElement).getPropertyValue("--text");
        context.lineCap = "round";
        for (let i = 2; i < points.length; i++) {
          const [a, b, c] = [points[i - 2], points[i - 1], points[i]];
          context.lineWidth = Math.max(0.4, c.width * (1 - (now - c.time) / LIFE));
          context.beginPath();
          context.moveTo((a.x + b.x) / 2, (a.y + b.y) / 2);
          context.quadraticCurveTo(b.x, b.y, (b.x + c.x) / 2, (b.y + c.y) / 2);
          context.stroke();
        }
        frame = points.length ? requestAnimationFrame(tick) : 0;
      };
      const { undo } = pointer(canvas, (event) => {
        const steps = event.getCoalescedEvents?.() ?? [];
        for (const step of steps.length ? steps : [event]) {
          const before = points.at(-1);
          const far = before ? Math.hypot(step.clientX - before.x, step.clientY - before.y) : 0;
          if (before && far < 2) continue;
          const width = Math.max(1.4, 7 - far * 0.14);
          points.push({ x: step.clientX, y: step.clientY, time: performance.now(), width: before ? before.width * 0.7 + width * 0.3 : width });
        }
        frame ||= requestAnimationFrame(tick);
      });
      return () => {
        cancelAnimationFrame(frame);
        undo();
      };
    },
  },
  voix: {
    name: "Voix",
    note: "Une petite onde accompagne la flèche : elle parle quand on bouge, se tait quand on lit.",
    attach() {
      const wave = node(`<span class="fx-pointer fx-bars" aria-hidden="true">${"<i></i>".repeat(5)}</span>`);
      const speak = voices([...wave.children]);
      let quiet = 0;
      const { undo } = pointer(wave, (event) => {
        wave.style.transform = `translate(${event.clientX}px, ${event.clientY}px)`;
        speak.stir(Math.hypot(event.movementX, event.movementY) / 90);
        // Gone while the visitor reads: five dots left on the text would only be in the way.
        clearTimeout(quiet);
        quiet = setTimeout(() => wave.classList.remove("is-here"), 700);
      });
      return () => {
        clearTimeout(quiet);
        speak.stop();
        undo();
      };
    },
  },
  inversion: {
    name: "Inversion",
    note: "Un disque passe le texte du noir au blanc, et s’ouvre en grand sur les titres.",
    attach() {
      const disc = node('<span class="fx-pointer fx-invert" aria-hidden="true"></span>');
      const body = springs([0, 0, 0.2], ([x, y, size]) => {
        disc.style.transform = `translate(${x}px, ${y}px) scale(${Math.max(0, size)})`;
      }, { stiffness: 300, damping: 27 });
      let here = false;
      const { undo } = pointer(disc, (event) => {
        const size = event.target.closest?.(TOUCHED) ? 0 : event.target.closest?.("h1, h2") ? 1.15 : 0.22;
        if (!here) body.jump(event.clientX, event.clientY, size);
        here = true;
        body.to(event.clientX, event.clientY, size);
      });
      return () => {
        body.stop();
        undo();
      };
    },
  },
};

// What the visitor of the tests chose to keep, tried on every version.
const KEY = "notitia-essais";
export const USUAL = { button: "ressort", link: "actuel", cursor: "aucun" };
export function chosen() {
  try {
    return { ...USUAL, ...JSON.parse(localStorage.getItem(KEY)) };
  } catch {
    return { ...USUAL };
  }
}
export const choose = (next) => localStorage.setItem(KEY, JSON.stringify({ ...chosen(), ...next }));
export const forget = () => localStorage.removeItem(KEY);

let undoCursor = () => {};
export function useCursor(name) {
  undoCursor();
  undoCursor = fine.matches && !calm.matches ? (CURSORS[name] ?? CURSORS.aucun).attach() : () => {};
}

export function applyChoice() {
  const { button, link, cursor } = chosen();
  useCursor(cursor);
  if (document.querySelector("[data-lab]")) return;
  for (const element of document.querySelectorAll("main .button:not(.compact)")) BUTTONS[button]?.attach(element);
  for (const element of document.querySelectorAll("main .more")) if (element.querySelector("[aria-hidden]")) LINKS[link]?.attach(element);
}
