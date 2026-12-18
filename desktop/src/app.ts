import { type ArrivalNews, type Arrived, BATCH_MS, LINE_MS, arrivalNews } from "./arrivals";
import { type Backend, BackendError } from "./backend";
import { confirmation } from "./dialog";
import { Player } from "./player";
import { type Prefs, apply, load, save } from "./prefs";
import { type Nav, type State, Store, initial, isRecording, without } from "./state";
import { t } from "./strings";
import type { Change, FileEnd, FileSent, Info, LinkedDevice, OrganisationChange } from "./wire";

const HOUR = 3_600_000;

const CONSENT_KEY = "notitia.consent.skip";
const MICROPHONE_KEY = "notitia.microphone";

// A convenience of this window alone: when the browser refuses its storage, the window works without it.
function remembered(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function remember(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Not kept: asked again next time.
  }
}

// What the views may do. They read the store and call these; none of them talks to the core on its own.
export class App {
  readonly store = new Store({ ...initial });
  readonly player: Player;
  private loading = 0;
  private notify: (message: string) => void = () => {};
  private hear: (news: ArrivalNews) => void = () => {};
  private languageChanged: () => void = () => {};
  private batch: Arrived[] = [];
  private batchEnd: ReturnType<typeof setTimeout> | undefined;

  constructor(readonly backend: Backend) {
    const prefs = load();
    apply(prefs);
    this.store.set({ demo: backend.demo, prefs });
    this.player = new Player(backend, (code) =>
      this.say(code === "locked" ? t.detail.audioLocked : code === "absent" ? t.detail.audioAbsent : t.detail.unreadable),
    );
    this.store.subscribe((state, previous) => this.follow(state, previous), { permanent: true });
  }

  // Called when the language changes: the views are drawn again in the new one.
  onLanguage(redraw: () => void): void {
    this.languageChanged = redraw;
  }

  onMessage(show: (message: string) => void): void {
    this.notify = show;
  }

  // Called once for the meetings a sync brought together, a few milliseconds apart.
  onArrivals(hear: (news: ArrivalNews) => void): void {
    this.hear = hear;
  }

  say(message: string): void {
    this.notify(message);
  }

  async start(): Promise<void> {
    try {
      const info: Info = await this.backend.open((event) => {
        this.store.dispatch(event);
        if (event.type === "changed" && event.arrived) this.arrive({ meeting: event.meeting.id, arrived: event.arrived });
      });
      this.store.set({ info });
      // Once at launch, then every hour, as the phone does: the core erases an audio only when it is asked to.
      void this.backend.maintain().catch(() => undefined);
      setInterval(() => void this.backend.maintain().catch(() => undefined), HOUR);
    } catch (error) {
      this.store.set({ openError: error instanceof BackendError ? error.code : "failed", ready: true });
    }
  }

  // Each arrival starts the wait again; what came before it stays in the batch.
  private arrive(arrived: Arrived): void {
    this.batch.push(arrived);
    clearTimeout(this.batchEnd);
    this.batchEnd = setTimeout(() => {
      const news = arrivalNews(this.batch, this.store.state.devices);
      this.batch = [];
      if (news) this.hear(news);
    }, BATCH_MS);
  }

  // The list showed the rows of these meetings: they glow, and are fresh no more.
  seen(ids: string[]): void {
    const { fresh, glowing } = this.store.state;
    const since = performance.now();
    const lit = Object.fromEntries(ids.flatMap((id) => (fresh[id] ? [[id, { arrived: fresh[id], since }] as const] : [])));
    this.store.set({ fresh: without(fresh, ids), glowing: { ...glowing, ...lit } });
    setTimeout(() => {
      const now = this.store.state.glowing;
      const done = Object.keys(lit).filter((id) => now[id]?.since === since);
      if (done.length > 0) this.store.set({ glowing: without(now, done) });
    }, LINE_MS);
  }

  // The meeting whole is read again whenever the core says it changed: its lines and its minutes come with it.
  private follow(state: State, previous: State): void {
    const meeting = state.meetings.find((candidate) => candidate.id === state.selectedId);
    const before = previous.meetings.find((candidate) => candidate.id === previous.selectedId);
    const moved =
      state.selectedId !== previous.selectedId ||
      meeting?.modifiedAt !== before?.modifiedAt ||
      meeting?.transcribedMs !== before?.transcribedMs ||
      meeting?.durationMs !== before?.durationMs;
    if (state.selectedId && moved && meeting) void this.loadDetail(state.selectedId);
    if (meeting) this.player.load(meeting.id, meeting.audioErasedAt === undefined ? meeting.durationMs : 0);
    else if (!state.selectedId) this.player.load("", 0);
    // Wherever it is chosen from. Known unopened only once the core has said it, which may come after the meeting a
    // file brought is already shown.
    const chosen = state.selectedId;
    const looked = chosen !== previous.selectedId || state.unopened !== previous.unopened;
    if (chosen && looked && state.unopened.includes(chosen)) void this.change({ type: "opened", meeting: chosen });
  }

  private async loadDetail(id: string): Promise<void> {
    const ticket = ++this.loading;
    try {
      const detail = await this.backend.meeting(id);
      if (ticket === this.loading && this.store.state.selectedId === id) {
        this.store.set({ detail, detailError: undefined });
      }
    } catch (error) {
      if (ticket === this.loading && this.store.state.selectedId === id) {
        this.store.set({ detail: undefined, detailError: error instanceof BackendError ? error.code : "failed" });
      }
    }
  }

  select(id: string | undefined): void {
    if (id === this.store.state.selectedId) return;
    this.store.set({ selectedId: id, detail: undefined, detailError: undefined });
  }

  setNav(nav: Nav): void {
    const same = JSON.stringify(nav) === JSON.stringify(this.store.state.nav);
    if (!same) this.store.set({ nav });
  }

  setPrefs(change: Partial<Prefs>): void {
    const before = this.store.state.prefs;
    const prefs = { ...before, ...change };
    save(prefs);
    apply(prefs);
    this.store.set({ prefs });
    if (prefs.language !== before.language) this.languageChanged();
  }

  setSearch(search: string): void {
    this.store.set({ search });
  }

  async change(change: Change): Promise<void> {
    try {
      await this.backend.apply(change);
    } catch {
      this.say(t.detail.unreadable);
    }
  }

  // What the app keeps beside the core. A refusal is told in words, never with a word of a meeting.
  async organise(change: OrganisationChange): Promise<boolean> {
    try {
      await this.backend.organise(change);
      return true;
    } catch (error) {
      const code = error instanceof BackendError ? error.code : "failed";
      this.say(code === "locked" ? t.org.locked : code === "invalid" ? t.nav.folderInvalid : t.detail.unreadable);
      return false;
    }
  }

  async trash(ids: string[]): Promise<void> {
    if (await this.organise({ type: "trash", meetings: ids })) this.say(t.org.trashed);
  }

  async restore(ids: string[]): Promise<void> {
    if (await this.organise({ type: "restore", meetings: ids })) this.say(t.org.restored);
  }

  async deleteForever(ids: string[]): Promise<void> {
    const sure = await confirmation({
      title: t.org.deleteForeverTitle,
      body: t.org.deleteForeverBody,
      confirm: t.org.deleteForever,
      danger: true,
    });
    if (sure) await this.organise({ type: "purge", meetings: ids });
  }

  async emptyTrash(): Promise<void> {
    const sure = await confirmation({
      title: t.org.emptyTrashTitle,
      body: t.org.emptyTrashBody,
      confirm: t.org.emptyTrash,
      danger: true,
    });
    if (sure) await this.organise({ type: "purge" });
  }

  async deleteFolder(id: string): Promise<void> {
    const sure = await confirmation({
      title: t.nav.deleteFolderTitle,
      body: t.nav.deleteFolderBody,
      confirm: t.nav.deleteFolder,
      danger: true,
    });
    if (sure) await this.organise({ type: "deleteFolder", folder: id });
  }

  async eraseAll(): Promise<void> {
    const sure = await confirmation({
      title: t.settingsView.eraseTitle,
      body: t.settingsView.eraseBody,
      confirm: t.settingsView.eraseAll,
      danger: true,
    });
    const all = this.store.state.meetings.map((meeting) => meeting.id);
    if (sure && all.length > 0) await this.change({ type: "delete", meetings: all });
  }

  // Looks at the model of transcription again, once it is put in place by hand or memory freed. The core answers with
  // its engines; a refusal of the call means the app is closing, and there is nothing to tell.
  async retryModel(): Promise<void> {
    await this.backend.retryModel().catch(() => undefined);
  }

  // ---- The devices

  // The QR of the panel « Appareils ». Rejects with the code of the app, `offline` or `locked`, which the panel words.
  invite(): Promise<string> {
    return this.backend.invite(t.devices.thisComputer);
  }

  // The panel is gone: the computer stops listening. A refusal means the app is closing, and there is nothing to tell.
  stopInviting(): void {
    void this.backend.stopInviting().catch(() => undefined);
  }

  // For good, here and on every linked device after the next synchronisation: a forgotten device is refused everywhere.
  // A meeting sent to another device as a file: undefined when the user closed the dialog. Rejects with a code.
  sendFile(meeting: string): Promise<FileSent | undefined> {
    return this.backend.sendFile(meeting, t.file.name, t.file.saveTitle);
  }

  pickFile(): Promise<boolean> {
    return this.backend.pickFile(t.file.pickTitle);
  }

  receiveFiles(waiting: () => void): void {
    void this.backend.receiveFiles(waiting).catch(() => undefined);
  }

  openFile(code: string): Promise<FileEnd> {
    return this.backend.openFile(code);
  }

  forgetFile(): void {
    void this.backend.forgetFile().catch(() => undefined);
  }

  // A meeting a file brought, shown among all the meetings.
  show(id: string): void {
    this.setNav({ kind: "all" });
    this.setSearch("");
    this.select(id);
  }

  async forgetDevice(device: LinkedDevice): Promise<void> {
    const sure = await confirmation({ title: t.devices.forgetTitle(device.name), body: t.devices.forgetBody, confirm: t.devices.forget, danger: true });
    if (sure) await this.change({ type: "forgetDevice", key: device.key });
  }

  // ---- The recorder

  // The reminder asked before each recording, unless the user turned it off (as on the Mac).
  needsConsent(): boolean {
    return remembered(CONSENT_KEY) !== "1";
  }

  skipConsent(skip: boolean): void {
    remember(CONSENT_KEY, skip ? "1" : null);
  }

  microphone(): string | undefined {
    return remembered(MICROPHONE_KEY) ?? undefined;
  }

  chooseMicrophone(name: string | undefined): void {
    remember(MICROPHONE_KEY, name ?? null);
  }

  async startRecording(): Promise<void> {
    if (isRecording(this.store.state.recorder)) return;
    // Ahead of UTC where this computer is: the core never asks the system for its time zone.
    const offset = -new Date().getTimezoneOffset();
    try {
      await this.backend.startRecording(offset, this.microphone());
    } catch {
      this.say(t.recorder.problems.unavailable);
    }
  }

  async recording(command: "pause" | "resume" | "stop" | "dismiss"): Promise<void> {
    try {
      await this.backend.recording(command);
    } catch {
      this.say(t.recorder.problems.unavailable);
    }
  }
}
