// rustsearch fingerprinting protection ("farbling", as in Brave).
//
// Fingerprinting scripts identify a browser by reading values that differ slightly from one
// machine to the next: the pixels of a drawn canvas, WebGL output, audio processing, the GPU
// name, the number of CPU cores. This script adds tiny, invisible changes to those values.
// The changes come from a seed derived from a random session key and the top-level site, so:
// - one site sees the same values for the whole session (pages keep working);
// - two sites see different values, so they cannot match the same visitor;
// - a new session gives new values everywhere.
//
// Injected by Rust before any page script, in every frame. The session key and the list of
// sites where shields are off are filled in by fingerprint.rs.
(() => {
  "use strict";
  const KEY = "__RUSTSEARCH_KEY__";
  const DISABLED = __RUSTSEARCH_DISABLED__;

  // The top-level site, also from inside iframes; same rule as `site_of` in Rust.
  let site = location.hostname;
  try {
    const ancestors = location.ancestorOrigins;
    if (ancestors && ancestors.length) site = new URL(ancestors[ancestors.length - 1]).hostname;
  } catch (_) {}
  site = (site || "").toLowerCase().replace(/^www\./, "");
  if (site && DISABLED.includes(site)) return;

  // --- Deterministic noise ------------------------------------------------------------------
  let seed = 0x811c9dc5; // FNV-1a over "key|site"
  for (const ch of KEY + "|" + site) seed = Math.imul(seed ^ ch.charCodeAt(0), 0x01000193);
  const mix = (a) => {
    a = Math.imul(a ^ (a >>> 16), 0x7feb352d);
    a = Math.imul(a ^ (a >>> 15), 0x846ca68b);
    return (a ^ (a >>> 16)) >>> 0;
  };
  seed = mix(seed);
  const noise = (n) => mix(seed ^ Math.imul(n, 0x9e3779b1));

  // --- Patching that looks native -----------------------------------------------------------
  // Patched functions keep their name and length, and print as native code.
  const natives = new WeakMap();
  const nativeToString = Function.prototype.toString;
  const toString = {
    toString() {
      return nativeToString.call(natives.get(this) || this);
    },
  }.toString;
  natives.set(toString, nativeToString);
  Object.defineProperty(Function.prototype, "toString", {
    value: toString, writable: true, configurable: true, enumerable: false,
  });
  const disguise = (fn, original) => {
    natives.set(fn, original);
    try {
      Object.defineProperty(fn, "name", { value: original.name });
      Object.defineProperty(fn, "length", { value: original.length });
    } catch (_) {}
    return fn;
  };
  const patch = (proto, name, make) => {
    try {
      const original = proto && proto[name];
      if (typeof original !== "function") return;
      Object.defineProperty(proto, name, {
        value: disguise(make(original), original),
        writable: true, configurable: true, enumerable: false,
      });
    } catch (_) {}
  };
  const patchGetter = (proto, name, make) => {
    try {
      const desc = proto && Object.getOwnPropertyDescriptor(proto, name);
      if (!desc || typeof desc.get !== "function") return;
      Object.defineProperty(proto, name, { ...desc, get: disguise(make(desc.get), desc.get) });
    } catch (_) {}
  };

  // --- Canvas -------------------------------------------------------------------------------
  // Flips the lowest bit of one color channel in about 1 visible pixel out of 16. The change
  // depends on the pixel's position, so reading the same area twice gives the same result.
  const farblePixels = (data, width, left, top) => {
    if (!width) return;
    for (let p = 0, count = data.length >> 2; p < count; p++) {
      const i = p << 2;
      if (data[i + 3] === 0) continue;
      const x = left + (p % width);
      const y = top + ((p / width) | 0);
      const r = noise(Math.imul(y, 65599) + x);
      if ((r & 15) !== 0) continue;
      data[i + ((r >>> 4) % 3)] ^= 1;
    }
  };

  const Ctx2D = window.CanvasRenderingContext2D && CanvasRenderingContext2D.prototype;
  const nativeGetImageData = Ctx2D && Ctx2D.getImageData;
  const farbleImageData = (getImageData) =>
    function (sx, sy, sw, sh, ...rest) {
      const image = getImageData.call(this, sx, sy, sw, sh, ...rest);
      farblePixels(image.data, image.width, Math.min(sx, sx + sw) | 0, Math.min(sy, sy + sh) | 0);
      return image;
    };
  patch(Ctx2D, "getImageData", farbleImageData);
  if (window.OffscreenCanvasRenderingContext2D) {
    patch(OffscreenCanvasRenderingContext2D.prototype, "getImageData", farbleImageData);
  }

  // Exports (toDataURL, toBlob) are made from a farbled copy, so the original canvas is
  // never changed. Works for 2D and WebGL canvases alike.
  const MAX_PIXELS = 16 * 1024 * 1024;
  const farbledCopy = (canvas, makeCanvas) => {
    const { width, height } = canvas;
    if (!width || !height || width * height > MAX_PIXELS || !nativeGetImageData) return null;
    try {
      const copy = makeCanvas(width, height);
      const ctx = copy.getContext("2d");
      ctx.drawImage(canvas, 0, 0);
      const image = nativeGetImageData.call(ctx, 0, 0, width, height);
      farblePixels(image.data, width, 0, 0);
      ctx.putImageData(image, 0, 0);
      return copy;
    } catch (_) {
      return null; // e.g. a cross-origin (tainted) canvas: the original call throws as usual
    }
  };
  const newCanvas = (width, height) => {
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    return canvas;
  };
  if (window.HTMLCanvasElement) {
    for (const name of ["toDataURL", "toBlob"]) {
      patch(HTMLCanvasElement.prototype, name, (original) =>
        function (...args) {
          return original.apply(farbledCopy(this, newCanvas) || this, args);
        });
    }
  }
  if (window.OffscreenCanvas && OffscreenCanvas.prototype.convertToBlob) {
    const newOffscreen = (width, height) => new OffscreenCanvas(width, height);
    patch(OffscreenCanvas.prototype, "convertToBlob", (original) =>
      function (...args) {
        return original.apply(farbledCopy(this, newOffscreen) || this, args);
      });
  }

  // --- WebGL --------------------------------------------------------------------------------
  const UNMASKED_VENDOR = 0x9245;
  const UNMASKED_RENDERER = 0x9246;
  const RGBA = 0x1908;
  const UNSIGNED_BYTE = 0x1401;
  for (const name of ["WebGLRenderingContext", "WebGL2RenderingContext"]) {
    const proto = window[name] && window[name].prototype;
    if (!proto) continue;
    // The exact graphics card name is one of the strongest fingerprints.
    patch(proto, "getParameter", (original) =>
      function (parameter) {
        if (parameter === UNMASKED_VENDOR) return "Google Inc.";
        if (parameter === UNMASKED_RENDERER) return "ANGLE (Generic GPU)";
        return original.apply(this, arguments);
      });
    patch(proto, "readPixels", (original) =>
      function (x, y, width, height, format, type, pixels) {
        const result = original.apply(this, arguments);
        if (pixels instanceof Uint8Array && format === RGBA && type === UNSIGNED_BYTE
            && arguments.length === 7) {
          farblePixels(pixels, width, x | 0, y | 0);
        }
        return result;
      });
  }

  // --- Audio --------------------------------------------------------------------------------
  // Scales each sample by a factor within a millionth of 1: inaudible, but enough to change
  // the sums fingerprinting scripts compute. Each channel is changed once.
  const audioFactor = (i) => 1 + ((noise(i) & 0xffff) / 0xffff - 0.5) * 2e-6;
  if (window.AudioBuffer) {
    const done = new WeakMap();
    patch(AudioBuffer.prototype, "getChannelData", (original) =>
      function (channel) {
        const data = original.apply(this, arguments);
        let channels = done.get(this);
        if (!channels) done.set(this, (channels = new Set()));
        if (!channels.has(channel)) {
          channels.add(channel);
          for (let i = 0; i < data.length; i++) data[i] *= audioFactor(i);
        }
        return data;
      });
    patch(AudioBuffer.prototype, "copyFromChannel", (original) =>
      function (destination, channel) {
        try {
          this.getChannelData(channel); // farbles the channel first
        } catch (_) {}
        return original.apply(this, arguments);
      });
  }
  if (window.AnalyserNode) {
    for (const name of ["getFloatFrequencyData", "getFloatTimeDomainData"]) {
      patch(AnalyserNode.prototype, name, (original) =>
        function (array) {
          const result = original.apply(this, arguments);
          if (array && array.length) {
            for (let i = 0; i < array.length; i++) array[i] *= audioFactor(i);
          }
          return result;
        });
    }
  }

  // --- Hardware -----------------------------------------------------------------------------
  // A plausible number of CPU cores, between 2 and the real one, fixed per site.
  if (window.Navigator) {
    patchGetter(Navigator.prototype, "hardwareConcurrency", (original) =>
      function () {
        const real = original.call(this);
        return real > 2 ? 2 + (seed % (real - 1)) : real;
      });
  }
})();
