// The stage: one canvas behind the interface that draws every disc on screen.
// The page lays out empty boxes; the stage paints a disc into each. Because
// discs belong to tracks rather than to pages, one that is still on screen
// after a change of page or order travels to its new box.
import type { Field } from "./field";
import { FRAGMENT, VERTEX } from "./shader";

/** How a disc is drawn now; read again every frame it moves. */
export interface Look {
  /** How far the track has been heard, or null when it is not loaded. */
  playedMs?: number | null;
  /** Keep the played moment at three o'clock, under the needle. */
  turning?: boolean;
  /** Sound is running, so there will be another frame. */
  live?: boolean;
  /** One half only: time runs from top to bottom, −1 left or 1 right. */
  half?: -1 | 0 | 1;
  /** The time a full turn stands for, when longer than the track. */
  axisMs?: number | null;
  alpha?: number;
}

/** A disc placed by a drawing rather than by a box: a point on the Atlas. */
export interface Placed {
  trackId: string;
  /** Centre, from the top left of the group's element. */
  x: number;
  y: number;
  size: number;
  alpha: number;
}

interface Rect {
  x: number;
  y: number;
  size: number;
}

/** What is left of a journey: an offset that a spring takes back to zero. */
interface Flight {
  off: [number, number, number, number]; // x, y, log size, alpha
  vel: [number, number, number, number];
  at: Rect | null;
  scroll: number;
}

interface Slot extends Flight {
  el: HTMLElement;
  trackId: string;
  look: () => Look;
}

interface Group {
  el: HTMLElement;
  items: () => Placed[];
  flights: Map<string, Flight>;
}

interface Ghost {
  rect: Rect;
  since: number;
}

interface Texture {
  field: Field;
  texture: WebGLTexture | null;
  used: number;
}

type Detail = "low" | "high";

const GHOST_MS = 450;
const MOST_TEXTURES = 600;
/** Boxes that move less than this did not change place. */
const JUMP = 24;

const still = () =>
  document.documentElement.dataset.reducedMotion === "true" ||
  matchMedia("(prefers-reduced-motion: reduce)").matches;

const rest = (): Flight => ({ off: [0, 0, 0, 0], vel: [0, 0, 0, 0], at: null, scroll: 0 });

export class Stage {
  private canvas: HTMLCanvasElement | null = null;
  private gl: WebGL2RenderingContext | null = null;
  private uniforms: Record<string, WebGLUniformLocation | null> = {};
  private slots = new Set<Slot>();
  private groups = new Set<Group>();
  private ghosts = new Map<string, Ghost>();
  private textures = new Map<string, Texture>();
  private frame = 0;
  private until = 0;
  private last = 0;

  attach(canvas: HTMLCanvasElement): () => void {
    this.canvas = canvas;
    this.start();
    const wake = () => this.wake();
    const lost = (e: Event) => {
      e.preventDefault();
      this.gl = null;
    };
    const restored = () => this.start();
    const events = ["scroll", "resize", "pointerdown", "keydown"] as const;
    for (const e of events) window.addEventListener(e, wake, { capture: true, passive: true });
    canvas.addEventListener("webglcontextlost", lost);
    canvas.addEventListener("webglcontextrestored", restored);
    // Anything that can move a box or change its colours.
    const changes = new MutationObserver(wake);
    changes.observe(document.body, { childList: true, subtree: true });
    changes.observe(document.documentElement, { attributes: true });
    return () => {
      cancelAnimationFrame(this.frame);
      this.frame = 0;
      for (const e of events) window.removeEventListener(e, wake, { capture: true });
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.removeEventListener("webglcontextrestored", restored);
      changes.disconnect();
      this.canvas = null;
      this.gl = null;
    };
  }

  private start() {
    const gl = this.canvas?.getContext("webgl2", { alpha: true, premultipliedAlpha: true }) ?? null;
    if (!gl) return;
    const program = gl.createProgram();
    for (const [type, source] of [
      [gl.VERTEX_SHADER, VERTEX],
      [gl.FRAGMENT_SHADER, FRAGMENT],
    ] as const) {
      const shader = gl.createShader(type);
      if (!shader) return;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      if (!gl.isContextLost()) console.error("Disc shader:", gl.getProgramInfoLog(program));
      return;
    }
    gl.useProgram(program);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    for (const name of [
      "uRect", "uView", "uPx", "uAlpha", "uTurn", "uHalf", "uPlayed", "uLive", "uSpan", "uDark", "uCell", "uBack",
    ]) {
      this.uniforms[name] = gl.getUniformLocation(program, name);
    }
    // Textures belong to a context; the fields they came from are kept.
    for (const t of this.textures.values()) t.texture = null;
    this.gl = gl;
    this.wake();
  }

  /** Give a track its picture. Coarse and fine ones are kept apart. */
  put(trackId: string, detail: Detail, field: Field) {
    const key = `${detail}:${trackId}`;
    const known = this.textures.get(key);
    if (known?.field === field) return;
    if (known?.texture) this.gl?.deleteTexture(known.texture);
    this.textures.set(key, { field, texture: null, used: performance.now() });
    if (this.textures.size > MOST_TEXTURES) this.forget();
    this.wake();
  }

  private forget() {
    const oldest = [...this.textures].sort((a, b) => a[1].used - b[1].used);
    for (const [key, t] of oldest.slice(0, MOST_TEXTURES / 4)) {
      if (t.texture) this.gl?.deleteTexture(t.texture);
      this.textures.delete(key);
    }
  }

  has(trackId: string): boolean {
    return this.textures.has(`low:${trackId}`) || this.textures.has(`high:${trackId}`);
  }

  /** Draw a track's disc in a box for as long as the box exists. */
  add(el: HTMLElement, trackId: string, look: () => Look): () => void {
    const slot: Slot = { ...rest(), el, trackId, look };
    this.slots.add(slot);
    this.wake();
    return () => {
      this.slots.delete(slot);
      this.leave(trackId, slot);
    };
  }

  /** Draw many discs inside one element, which clips them. */
  addGroup(el: HTMLElement, items: () => Placed[]): () => void {
    const group: Group = { el, items, flights: new Map() };
    this.groups.add(group);
    this.wake();
    return () => {
      this.groups.delete(group);
      for (const [trackId, flight] of group.flights) this.leave(trackId, flight);
    };
  }

  private leave(trackId: string, flight: Flight) {
    if (flight.at) this.ghosts.set(trackId, { rect: flight.at, since: performance.now() });
    this.wake();
  }

  wake(ms = 700) {
    this.until = Math.max(this.until, performance.now() + ms);
    if (this.frame || !this.gl) return;
    this.last = performance.now();
    this.frame = requestAnimationFrame(this.tick);
  }

  private tick = (now: number) => {
    this.frame = 0;
    const live = this.draw(now, Math.min(0.25, Math.max(0, now - this.last) / 1000));
    this.last = now;
    if ((live || now < this.until) && this.gl) this.frame = requestAnimationFrame(this.tick);
  };

  /** Move a disc one step along its way and return where it is. */
  private fly(f: Flight, trackId: string, to: Rect, scroll: number, now: number, dt: number) {
    const calm = still();
    if (f.at === null) {
      const from = this.ghosts.get(trackId);
      if (from) {
        this.ghosts.delete(trackId);
        f.off = [from.rect.x - to.x, from.rect.y - to.y, Math.log(from.rect.size / to.size), 0];
      } else {
        f.off = [0, 0, -0.35, -1];
      }
    } else if (scroll === f.scroll) {
      const before = { x: f.at.x - f.off[0], y: f.at.y - f.off[1] };
      const dx = before.x - to.x;
      const dy = before.y - to.y;
      if (Math.hypot(dx, dy) > JUMP) {
        f.off[0] += dx;
        f.off[1] += dy;
        this.until = Math.max(this.until, now + 700);
      }
    }
    if (calm) f.off = [0, 0, 0, 0];
    let moving = false;
    for (let i = 0; i < 4; i++) {
      // A spring with a slight overshoot; opacity has none.
      const [k, c] = i === 3 ? [220, 30] : [170, 21];
      const steps = Math.max(1, Math.ceil(dt / 0.008));
      const h = dt / steps;
      for (let s = 0; s < steps; s++) {
        f.vel[i]! += (-k * f.off[i]! - c * f.vel[i]!) * h;
        f.off[i]! += f.vel[i]! * h;
      }
      if (Math.abs(f.off[i]!) > 0.002 || Math.abs(f.vel[i]!) > 0.02) moving = true;
      else f.off[i] = f.vel[i] = 0;
    }
    f.scroll = scroll;
    f.at = { x: to.x + f.off[0], y: to.y + f.off[1], size: to.size * Math.exp(f.off[2]) };
    return { rect: f.at, alpha: Math.max(0, Math.min(1, 1 + f.off[3])), moving };
  }

  private draw(now: number, dt: number): boolean {
    const { gl, canvas } = this;
    if (!gl || !canvas) return false;
    const frame = canvas.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const width = Math.round(frame.width * dpr);
    const height = Math.round(frame.height * dpr);
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    gl.viewport(0, 0, width, height);
    gl.disable(gl.SCISSOR_TEST);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.uniform2f(this.uniforms.uView!, frame.width, frame.height);
    gl.uniform1f(this.uniforms.uPx!, 1 / dpr);
    gl.uniform1f(this.uniforms.uDark!, document.documentElement.dataset.theme === "dark" ? 1 : 0);

    let live = false;
    const paint = (trackId: string, rect: Rect, alpha: number, look: Look, backed = false) => {
      const { x, y, size } = rect;
      const outside = x > frame.width || y > frame.height || x + size < 0 || y + size < 0;
      if (outside || size < 1 || alpha <= 0) return;
      const t = this.pick(trackId, size, now);
      if (!t) return;
      const u = this.uniforms;
      const axis = Math.max(look.axisMs ?? 0, t.field.durationMs, 1);
      const played = look.playedMs == null ? null : look.playedMs / axis;
      gl.uniform4f(u.uRect!, x, y, size, size);
      gl.uniform1f(u.uAlpha!, alpha);
      gl.uniform1f(u.uBack!, backed ? 1 : 0);
      gl.uniform1f(u.uTurn!, look.turning ? (played ?? 0) - 0.25 : 0);
      gl.uniform1f(u.uHalf!, look.half ?? 0);
      gl.uniform1f(u.uPlayed!, played ?? -1);
      gl.uniform1f(u.uLive!, look.live ? 1 : 0);
      gl.uniform1f(u.uSpan!, t.field.durationMs / axis);
      gl.uniform1f(u.uCell!, size > 400 ? 7 : Math.max(2.6, size / 58));
      gl.bindTexture(gl.TEXTURE_2D, t.texture);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    };

    for (const slot of this.slots) {
      const box = slot.el.getBoundingClientRect();
      if (box.width === 0) continue;
      const scroll = slot.el.closest(".sm-scroll")?.scrollTop ?? 0;
      const to = { x: box.left - frame.left, y: box.top - frame.top, size: box.width };
      // Arrive when there is something to show, so a disc never pops in late.
      if (!this.has(slot.trackId)) continue;
      const step = this.fly(slot, slot.trackId, to, scroll, now, dt);
      const look = slot.look();
      if (step.moving || look.live) live = true;
      paint(slot.trackId, step.rect, step.alpha * (look.alpha ?? 1), look);
    }

    for (const group of this.groups) {
      const box = group.el.getBoundingClientRect();
      gl.enable(gl.SCISSOR_TEST);
      gl.scissor(
        Math.round((box.left - frame.left) * dpr),
        Math.round((frame.bottom - box.bottom) * dpr),
        Math.max(0, Math.round(box.width * dpr)),
        Math.max(0, Math.round(box.height * dpr)),
      );
      for (const p of group.items()) {
        if (!this.has(p.trackId)) continue;
        const to = {
          x: box.left - frame.left + p.x - p.size / 2,
          y: box.top - frame.top + p.y - p.size / 2,
          size: p.size,
        };
        let flight = group.flights.get(p.trackId);
        if (!flight) group.flights.set(p.trackId, (flight = rest()));
        // Panning and zooming follow the hand, so only arrivals are animated.
        else if (flight.at) flight.at = { ...to, x: to.x + flight.off[0], y: to.y + flight.off[1] };
        const step = this.fly(flight, p.trackId, to, 0, now, dt);
        if (step.moving) live = true;
        paint(p.trackId, step.rect, step.alpha * p.alpha, {}, true);
      }
      gl.disable(gl.SCISSOR_TEST);
    }

    for (const [trackId, ghost] of this.ghosts) {
      const age = (now - ghost.since) / GHOST_MS;
      if (age >= 1 || still()) this.ghosts.delete(trackId);
      else paint(trackId, ghost.rect, 1 - age, {});
      live = true;
    }
    return live;
  }

  private pick(trackId: string, size: number, now: number): Texture | null {
    const low = this.textures.get(`low:${trackId}`);
    const high = this.textures.get(`high:${trackId}`);
    const t = size > 220 ? (high ?? low) : (low ?? high);
    const gl = this.gl;
    if (!t || !gl) return null;
    t.used = now;
    if (!t.texture) {
      const { columns, rows, energy } = t.field;
      t.texture = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, t.texture);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, columns, rows, 0, gl.RED, gl.UNSIGNED_BYTE, energy);
      for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) {
        gl.texParameteri(gl.TEXTURE_2D, p, gl.CLAMP_TO_EDGE);
      }
      for (const p of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) {
        gl.texParameteri(gl.TEXTURE_2D, p, gl.LINEAR);
      }
    }
    return t;
  }
}
