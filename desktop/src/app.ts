import { type Backend, BackendError } from "./backend";
import { confirmation } from "./dialog";
import { type Prefs, apply, load, save } from "./prefs";
import { type Nav, type State, Store, initial } from "./state";
import { t } from "./strings";
import type { Change, Info } from "./wire";

// What the views may do. They read the store and call these; none of them talks to the core on its own.
export class App {
  readonly store = new Store({ ...initial });
  private loading = 0;
  private notify: (message: string) => void = () => {};
  private languageChanged: () => void = () => {};

  constructor(readonly backend: Backend) {
    const prefs = load();
    apply(prefs);
    this.store.set({ demo: backend.demo, prefs });
    this.store.subscribe((state, previous) => this.follow(state, previous), { permanent: true });
  }

  // Called when the language changes: the views are drawn again in the new one.
  onLanguage(redraw: () => void): void {
    this.languageChanged = redraw;
  }

  onMessage(show: (message: string) => void): void {
    this.notify = show;
  }

  say(message: string): void {
    this.notify(message);
  }

  async start(): Promise<void> {
    try {
      const info: Info = await this.backend.open((event) => this.store.dispatch(event));
      this.store.set({ info });
    } catch (error) {
      this.store.set({ openError: error instanceof BackendError ? error.code : "failed", ready: true });
    }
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
}
