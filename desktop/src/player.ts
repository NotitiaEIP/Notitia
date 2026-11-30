import { type Backend, SOUND_CHUNK_MS, SOUND_RATE } from "./backend";

// Plays a meeting back from the core, a minute at a time: no call holds an hour of sound in memory, and the next
// minute is asked for while the current one plays, so the join is not heard.
export class Player {
  playing = false;
  private context?: AudioContext;
  private generation = 0;
  private sources: AudioBufferSourceNode[] = [];
  private anchor = { time: 0, ms: 0 };
  private resting = 0;
  private id = "";
  private duration = 0;
  private ticker?: ReturnType<typeof setInterval>;
  private listeners = new Set<() => void>();

  constructor(
    private readonly backend: Backend,
    private readonly failed: (code: string) => void,
  ) {}

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  // Another meeting: what plays stops.
  load(id: string, durationMs: number): void {
    if (id === this.id && durationMs === this.duration) return;
    this.halt();
    this.id = id;
    this.duration = durationMs;
    this.resting = 0;
    this.changed();
  }

  get meeting(): string {
    return this.id;
  }

  get length(): number {
    return this.duration;
  }

  position(): number {
    if (!this.playing || !this.context) return this.resting;
    const played = (this.context.currentTime - this.anchor.time) * 1000;
    return Math.min(this.duration, Math.max(0, this.anchor.ms + played));
  }

  pause(): void {
    this.resting = this.position();
    this.halt();
    this.changed();
  }

  async play(fromMs: number = this.resting): Promise<void> {
    this.halt();
    const generation = this.generation;
    const context = (this.context ??= new AudioContext());
    try {
      await context.resume();
      if (generation !== this.generation) return;
      this.playing = true;
      this.resting = fromMs >= this.duration ? 0 : fromMs;
      let at = this.resting;
      let when = context.currentTime + 0.05;
      this.anchor = { time: when, ms: at };
      this.ticker = setInterval(() => this.changed(), 250);
      this.changed();

      let next = this.backend.sound(this.id, at, SOUND_CHUNK_MS);
      while (generation === this.generation && at < this.duration) {
        const pcm = await next;
        if (generation !== this.generation || pcm.length === 0) break;
        at += (pcm.length / SOUND_RATE) * 1000;
        next = at < this.duration ? this.backend.sound(this.id, at, SOUND_CHUNK_MS) : Promise.resolve(new Int16Array());
        next.catch(() => undefined);

        const buffer = context.createBuffer(1, pcm.length, SOUND_RATE);
        const channel = buffer.getChannelData(0);
        pcm.forEach((sample, index) => {
          channel[index] = sample / 32768;
        });
        const source = context.createBufferSource();
        source.buffer = buffer;
        source.connect(context.destination);
        source.start(when);
        this.sources.push(source);
        when += buffer.duration;
        // Not a minute further than it must be.
        await this.until(() => generation !== this.generation || when - context.currentTime < 20);
      }
      await this.until(() => generation !== this.generation || context.currentTime >= when);
      if (generation === this.generation) {
        this.resting = 0;
        this.halt();
        this.changed();
      }
    } catch (error) {
      if (generation === this.generation) {
        this.halt();
        this.changed();
        this.failed(error instanceof Error ? error.message : "failed");
      }
    }
  }

  private halt(): void {
    this.generation += 1;
    for (const source of this.sources) {
      try {
        source.stop();
      } catch {
        // Already ended.
      }
      source.disconnect();
    }
    this.sources = [];
    this.playing = false;
    clearInterval(this.ticker);
  }

  private until(condition: () => boolean): Promise<void> {
    return new Promise((resolve) => {
      const check = () => (condition() ? resolve() : setTimeout(check, 200));
      check();
    });
  }

  private changed(): void {
    for (const listener of this.listeners) listener();
  }
}
