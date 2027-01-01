// Плагин Альфреда: выполняет только перечисленные ниже операции. Никакого кода из сообщений.
// Пределы повторяют проверку Альфреда (crates/alfred-figma/src/ops.rs).
'use strict';

const MAX_OPS = 2000;
const MAX_TEXT = 2000;
const WEIGHTS = { 100: 'Thin', 200: 'Extra Light', 300: 'Light', 400: 'Regular', 500: 'Medium',
  600: 'Semi Bold', 700: 'Bold', 800: 'Extra Bold', 900: 'Black' };
const ALIGN = { start: 'MIN', center: 'CENTER', end: 'MAX', between: 'SPACE_BETWEEN' };
const PINS = { min: 'MIN', center: 'CENTER', max: 'MAX', stretch: 'STRETCH', scale: 'SCALE' };

let cancelled = -1;
let busy = false;

function need(ok, why) { if (!ok) throw new Error(why); }

function rgba(hex) {
  need(typeof hex === 'string' && /^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(hex), 'bad color');
  const n = (i) => parseInt(hex.slice(i, i + 2), 16) / 255;
  return { r: n(1), g: n(3), b: n(5), a: hex.length === 9 ? n(7) : 1 };
}

function solid(hex) {
  const c = rgba(hex);
  return { type: 'SOLID', color: { r: c.r, g: c.g, b: c.b }, opacity: c.a };
}

function paints(paint) {
  if (typeof paint === 'string') return [solid(paint)];
  const g = paint.gradient;
  const a = (g.angle || 0) * Math.PI / 180;
  const c = Math.cos(a);
  const s = Math.sin(a);
  return [{
    type: 'GRADIENT_LINEAR',
    gradientTransform: [[c, s, 0.5 - 0.5 * c - 0.5 * s], [-s, c, 0.5 + 0.5 * s - 0.5 * c]],
    gradientStops: g.stops.map((x) => ({ position: x.at, color: rgba(x.color) })),
  }];
}

function shadows(list) {
  return list.map((e) => ({
    type: 'DROP_SHADOW', color: rgba(e.color), offset: { x: e.x || 0, y: e.y || 0 },
    radius: e.blur, spread: e.spread || 0, visible: true, blendMode: 'NORMAL',
  }));
}

async function font(spec) {
  const style = WEIGHTS[Math.round((spec.weight || 400) / 100) * 100] || 'Regular';
  const family = spec.font || 'Inter';
  const tries = [{ family, style }, { family: 'Inter', style }, { family: 'Inter', style: 'Regular' }];
  for (const name of tries) {
    try { await figma.loadFontAsync(name); return name; } catch (e) { /* следующий */ }
  }
  throw new Error('font');
}

function styleOf(job, ref) {
  const style = job.styles.get(ref.slice(1));
  need(style, 'unknown style');
  return style;
}

function nodeOf(job, id) {
  const node = job.nodes.get(id);
  need(node && !node.removed, 'unknown node');
  return node;
}

async function fill(job, node, paint) {
  if (typeof paint === 'string' && paint[0] === '@') await node.setFillStyleIdAsync(styleOf(job, paint).id);
  else node.fills = paints(paint);
}

async function look(job, node, op) {
  if (op.fill !== undefined) await fill(job, node, op.fill);
  if (op.stroke) {
    node.strokes = [solid(op.stroke.color)];
    if (op.stroke.weight !== undefined) node.strokeWeight = op.stroke.weight;
  }
  if (op.radius !== undefined && 'cornerRadius' in node) node.cornerRadius = op.radius;
  if (typeof op.effects === 'string') await node.setEffectStyleIdAsync(styleOf(job, op.effects).id);
  else if (op.effects) node.effects = shadows(op.effects);
}

// Добавить в родителя (или на страницу справа от всего, чтобы не накрыть чужую работу).
function place(job, node, op) {
  if (op.parent) {
    nodeOf(job, op.parent).appendChild(node);
  } else {
    if (job.nextX === null) {
      job.nextX = figma.currentPage.children.reduce(
        (max, n) => (n === node ? max : Math.max(max, n.x + n.width + 200)), 0);
    }
    figma.currentPage.appendChild(node);
  }
  if (op.x !== undefined) node.x = op.x;
  else if (!op.parent) node.x = job.nextX;
  if (op.y !== undefined) node.y = op.y;
}

function resize(node, w, h) {
  const width = typeof w === 'number' ? w : node.width;
  const height = typeof h === 'number' ? h : node.height;
  node.resize(width, height);
}

// «fill» и «hug» имеют смысл только внутри авто-раскладки; иначе остаётся как есть.
function sizing(node, w, h) {
  const set = (key, v) => {
    const mode = typeof v === 'number' ? 'FIXED' : v === 'fill' ? 'FILL' : v === 'hug' ? 'HUG' : null;
    if (mode) try { node[key] = mode; } catch (e) { /* не тот родитель */ }
  };
  set('layoutSizingHorizontal', w);
  set('layoutSizingVertical', h);
}

async function shape(job, node, op) {
  node.name = op.name || op.id;
  place(job, node, op);
  if (typeof op.w === 'number' || typeof op.h === 'number') resize(node, op.w, op.h);
  sizing(node, op.w, op.h);
  await look(job, node, op);
  job.nodes.set(op.id, node);
}

const OPS = {
  async create_style(job, op) {
    let style;
    if (op.paint !== undefined) {
      style = figma.createPaintStyle();
      style.paints = paints(op.paint);
    } else if (op.text) {
      const name = await font(op.text);
      style = figma.createTextStyle();
      style.fontName = name;
      style.fontSize = op.text.size;
      if (op.text.line_height) style.lineHeight = { unit: 'PIXELS', value: op.text.line_height };
      job.fonts.set(op.id, name);
    } else {
      style = figma.createEffectStyle();
      style.effects = shadows(op.effects);
    }
    style.name = 'Alfred/' + job.name + '/' + op.name;
    job.styles.set(op.id, style);
  },

  async create_frame(job, op) {
    const node = figma.createFrame();
    node.name = op.name;
    node.fills = [];
    const l = op.layout;
    if (l) {
      node.layoutMode = l.dir === 'row' ? 'HORIZONTAL' : 'VERTICAL';
      node.itemSpacing = l.gap || 0;
      const p = Array.isArray(l.pad) ? l.pad : [0, 1, 2, 3].map(() => l.pad || 0);
      node.paddingTop = p[0];
      node.paddingRight = p[1];
      node.paddingBottom = p[2];
      node.paddingLeft = p[3];
      if (l.justify) node.primaryAxisAlignItems = ALIGN[l.justify];
      if (l.align && l.align !== 'between') node.counterAxisAlignItems = ALIGN[l.align];
      if (l.wrap && l.dir === 'row') node.layoutWrap = 'WRAP';
      node.primaryAxisSizingMode = 'AUTO';
      node.counterAxisSizingMode = 'AUTO';
    }
    place(job, node, op);
    resize(node, op.w, op.h);
    sizing(node, op.w === undefined && l ? 'hug' : op.w, op.h === undefined && l ? 'hug' : op.h);
    await look(job, node, op);
    job.nodes.set(op.id, node);
  },

  async add_text(job, op) {
    need(typeof op.text === 'string' && op.text.length <= MAX_TEXT * 2, 'text too long');
    const ref = typeof op.style === 'string' ? styleOf(job, op.style) : null;
    const name = ref ? ref.fontName : await font(op.style);
    await figma.loadFontAsync(name);
    const node = figma.createText();
    node.fontName = name;
    node.characters = op.text;
    if (ref) {
      await node.setTextStyleIdAsync(ref.id);
    } else {
      node.fontSize = op.style.size;
      if (op.style.line_height) node.lineHeight = { unit: 'PIXELS', value: op.style.line_height };
    }
    if (op.align) node.textAlignHorizontal = op.align.toUpperCase();
    place(job, node, op);
    if (typeof op.w === 'number') {
      node.textAutoResize = 'HEIGHT';
      node.resize(op.w, node.height);
    } else if (op.w === 'fill') {
      node.textAutoResize = 'HEIGHT';
      sizing(node, 'fill');
    }
    if (op.color !== undefined) await fill(job, node, op.color);
    job.nodes.set(op.id, node);
  },

  async rect(job, op) { await shape(job, figma.createRectangle(), op); },
  async ellipse(job, op) { await shape(job, figma.createEllipse(), op); },

  async line(job, op) {
    const node = figma.createLine();
    node.name = op.name || op.id;
    place(job, node, op);
    if (typeof op.w === 'number') node.resize(op.w, 0);
    sizing(node, op.w);
    node.strokes = [solid('#000000')];
    await look(job, node, { stroke: op.stroke, effects: op.effects });
    job.nodes.set(op.id, node);
  },

  async vector(job, op) {
    const node = figma.createVector();
    need(/^[MLQCZ0-9 .-]+$/.test(op.path), 'bad path');
    node.vectorPaths = [{ windingRule: 'NONZERO', data: op.path }];
    node.strokes = [];
    await shape(job, node, op);
  },

  async apply_style(job, op) {
    const node = nodeOf(job, op.target);
    const style = styleOf(job, '@' + op.style);
    if (style.type === 'PAINT') await node.setFillStyleIdAsync(style.id);
    else if (style.type === 'EFFECT') await node.setEffectStyleIdAsync(style.id);
    else {
      await figma.loadFontAsync(style.fontName);
      await node.setTextStyleIdAsync(style.id);
    }
  },

  async create_component(job, op) {
    const frame = nodeOf(job, op.from);
    // Путь до каждого узла внутри: по нему потом меняются тексты экземпляров.
    const paths = new Map();
    for (const entry of job.nodes) {
      const path = [];
      let n = entry[1];
      while (n && !n.removed && n !== frame && n.parent) {
        path.unshift(n.parent.children.indexOf(n));
        n = n.parent;
      }
      if (n === frame && path.length) paths.set(entry[0], path);
    }
    const component = figma.createComponentFromNode(frame);
    job.nodes.set(op.from, component);
    job.paths.set(op.from, paths);
    for (const entry of paths) {
      job.nodes.set(entry[0], entry[1].reduce((n, i) => n.children[i], component));
    }
  },

  async instance(job, op) {
    const component = nodeOf(job, op.component);
    const node = component.createInstance();
    place(job, node, op);
    sizing(node, component.layoutSizingHorizontal === 'FILL' ? 'fill' : undefined);
    const paths = job.paths.get(op.component);
    const texts = op.texts || {};
    for (const id of Object.keys(texts)) {
      const path = paths && paths.get(id);
      need(path, 'unknown text in component');
      const text = path.reduce((n, i) => n.children[i], node);
      need(text.type === 'TEXT' && texts[id].length <= MAX_TEXT * 2, 'bad text');
      await figma.loadFontAsync(text.fontName);
      text.characters = texts[id];
    }
    job.nodes.set(op.id, node);
  },

  async group(job, op) {
    const children = op.children.map((id) => nodeOf(job, id));
    const node = figma.group(children, children[0].parent);
    node.name = op.name;
    job.nodes.set(op.id, node);
  },

  async set_constraints(job, op) {
    nodeOf(job, op.target).constraints = { horizontal: PINS[op.horizontal], vertical: PINS[op.vertical] };
  },

  async select_and_zoom(job, op) {
    const nodes = op.targets.map((id) => nodeOf(job, id));
    figma.currentPage.selection = nodes;
    figma.viewport.scrollAndZoomIntoView(nodes);
  },

  async export_png(job, op) {
    const bytes = await nodeOf(job, op.node).exportAsync({
      format: 'PNG', constraint: { type: 'SCALE', value: op.scale || 1 },
    });
    figma.ui.postMessage({ type: 'png', bytes });
  },
};

async function run(message) {
  const ops = message.ops;
  need(Array.isArray(ops) && ops.length <= MAX_OPS, 'too many ops');
  const job = {
    name: String(message.name).slice(0, 100),
    nodes: new Map(), styles: new Map(), fonts: new Map(), paths: new Map(), nextX: null,
  };
  await figma.loadFontAsync({ family: 'Inter', style: 'Regular' });
  for (let i = 0; i < ops.length; i += 1) {
    // Дать дойти отмене.
    if (i % 20 === 0) await new Promise((resolve) => setTimeout(resolve, 0));
    if (cancelled === message.job) break;
    const report = { type: 'op', job: message.job, i, ok: true };
    try {
      const op = ops[i];
      need(op && Object.prototype.hasOwnProperty.call(OPS, op.op), 'unknown op');
      await OPS[op.op](job, op);
    } catch (e) {
      report.ok = false;
      report.error = String(e && e.message ? e.message : e).slice(0, 200);
    }
    figma.ui.postMessage(report);
  }
  figma.commitUndo();
}

figma.showUI(__html__, { width: 260, height: 130, themeColors: true });

figma.ui.onmessage = async (message) => {
  if (message.type === 'load_token') {
    const token = await figma.clientStorage.getAsync('token');
    figma.ui.postMessage({ type: 'token', token: typeof token === 'string' ? token : '' });
  } else if (message.type === 'save_token') {
    await figma.clientStorage.setAsync('token', String(message.token).slice(0, 128));
  } else if (message.type === 'cancel') {
    cancelled = message.job;
  } else if (message.type === 'job' && !busy) {
    busy = true;
    try {
      await run(message);
    } catch (e) {
      figma.notify('Альфред: задание не выполнено', { error: true });
    } finally {
      busy = false;
      figma.ui.postMessage({ type: 'done', job: message.job });
    }
  }
};
