// A real mouse drag between two screen points (1280 x 800 frame, as `shot` takes it):
//   node tools/agent/harness.mjs scenario mouse-drag <x0> <y0> <x1> <y1>
// e.g. an inventory item onto a taskbar slot. Returns the taskbar's item row after the drop.
export default async function (h, { pos }) {
  const [x0, y0, x1, y1] = pos.map(Number);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const m = h.page.mouse;
  await m.move(x0, y0);
  await m.down();
  await sleep(120);
  for (let i = 1; i <= 12; i += 1) {
    await m.move(x0 + ((x1 - x0) * i) / 12, y0 + ((y1 - y0) * i) / 12);
    await sleep(25);
  }
  await m.up();
  await sleep(500);
  return h.page.evaluate(() => window.__flyffDebug.features.taskbar?.()?.items?.[0] ?? null);
}
