// The Words pane with no words (AJ 2026-12-05: "there should be a button here for me to
// run transcription/download models"). A project made the way an agent makes one
// (project_new, source_add, a cut that plays the source) has a video nobody has heard: the
// pane says "No transcript for this video yet." and, under it, "Transcribe this video"
// when the speech model is on this machine, else the offer to download it (never clicked
// here: it is a real download). The source's file does not exist, so the try ends at
// once: the pane then says why above the button, and trying again is one press. Needs no
// test video.
import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { STATE } from "./global-setup";
import { openCutFromHome } from "./lab";
import { openTab } from "./tabs";

test.skip(!!process.env.GMCLIP_S2A, "GMCLIP_S2A runs the S2a spec on its own");

const SEC = 705_600_000;

test("no words: transcribe this video, or download the speech model", async ({ browser }) => {
  test.setTimeout(180_000);
  const s = JSON.parse(readFileSync(STATE, "utf8")) as { port: number; token: string };
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript((info) => {
    (globalThis as unknown as { __GMCLIP_DEV_BRIDGE__: unknown }).__GMCLIP_DEV_BRIDGE__ = info;
  }, { port: s.port, token: s.token });
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-booted", "1", { timeout: 60_000 });
  type Reply = { ok: boolean; output?: unknown; error?: unknown };
  const call = async <T,>(command: string, args: Record<string, unknown>, project?: string): Promise<T> => {
    const r = await page.evaluate(
      ([c, a, p]) => (globalThis as unknown as { __gmclipBridgeCall: (c: string, a: unknown, p?: string) => Promise<Reply> }).__gmclipBridgeCall(c as string, a, p as string | undefined),
      [command, args, project] as const,
    );
    if (!r.ok) throw new Error(`${command}: ${JSON.stringify(r.error)}`);
    return r.output as T;
  };

  // a project with one video nobody has heard, and a framed cut that plays it
  const name = `Unheard ${Date.now()}`;
  const p = await call<{ id: string }>("project_new", { name });
  const source = (await call<{ id: string }>("source_add", {
    path: join(tmpdir(), `gmclip-no-such-video-${Date.now()}.mp4`),
    fingerprint: "fp-unheard",
    probe: { duration: 60 * SEC, tracks: [{ index: 0, kind: "video", codec: "h264", width: 1920, height: 1080, fps: { num: 30, den: 1 }, timescale: 15360, gop_max_s: 2.0 }], audio_tracks: [] },
  }, p.id)).id;
  const cut = (await call<{ cut: string }>("cut_create", { title: "Unheard cut" }, p.id)).cut;
  // (as a whole-video cut is made: captions off, they need a transcript)
  await call("caption_set", { cut, enabled: false }, p.id);
  const framing = (await call<{ id: string }>("framing_create", { cut, name: "16:9", w: 1920, h: 1080, fps: { num: 30, den: 1 } }, p.id)).id;
  await call("layer_add", { owner: { framing }, role: { region: "screen" }, crop: { x: 0, y: 0, w: 1, h: 1 }, place: { x: 0, y: 0, w: 1 }, z: 0 }, p.id);
  await call("part_add", { cut, media: { source }, src_in: 0, src_out: 10 * SEC, role: "hook" }, p.id);
  type Status = { sources: { source: string; phase: string; transcript: boolean; error: string | null; asr_error: string | null }[] };
  expect((await call<Status>("analysis_status", {}, p.id)).sources[0]).toMatchObject({ source, phase: "none", transcript: false });

  await page.reload();
  await openCutFromHome(page, name, "Unheard cut");
  await openTab(page, "Words");
  const empty = page.getByTestId("transcript-empty");
  await expect(empty).toContainText("No transcript for this video yet.");
  // nothing is being heard: no progress strip, and the offer under the line
  await expect(page.getByTestId("transcribing")).toHaveCount(0);
  const start = empty.getByTestId("transcribe-start");
  const download = empty.getByTestId("download-model");
  await expect(start.or(download)).toBeVisible({ timeout: 60_000 });

  const models = await call<{ installed: boolean }>("models_status", {});
  if (!models.installed) {
    // no speech model on this machine: the download is offered by its size, and nothing
    // is fetched until a person clicks
    await expect(empty).toContainText("The speech model is not on this");
    await expect(download).toHaveText(/^(Download speech model \(\d+ MB\)|Resume download)$/);
    await expect(start).toHaveCount(0);
    expect(errors).toEqual([]);
    return;
  }
  await expect(download).toHaveCount(0);
  await expect(start).toHaveText("Transcribe this video");
  await expect(start).toBeEnabled();
  await expect(empty.getByTestId("transcribe-error")).toHaveCount(0);

  // from the keyboard: the job starts, finds no file, and the pane says why
  await start.focus();
  await page.keyboard.press("Enter");
  const why = empty.getByTestId("transcribe-error");
  await expect(why).toContainText("The last try stopped:", { timeout: 60_000 });
  await expect(page.getByTestId("transcribing")).toHaveCount(0);
  const failed = (await call<Status>("analysis_status", {}, p.id)).sources[0]!;
  expect(failed.transcript).toBe(false);
  expect(failed.asr_error ?? failed.error).toBeTruthy();
  await expect(why).toContainText((failed.asr_error ?? failed.error)!);
  // the keyboard stayed in the pane, and the retry is one press away
  expect(await page.evaluate(() => !!document.activeElement?.closest("[data-testid=transcript-pane]"))).toBe(true);
  await expect(start).toBeEnabled();
  // the command itself: with nothing being heard, asking again starts again (it is not
  // stuck on the try that ended), and the pane comes back to the same offer
  const settled = () => expect.poll(async () => (await call<Status>("analysis_status", {}, p.id)).sources[0]!.phase, { timeout: 60_000 }).toMatch(/^(failed|done)$/);
  await settled();
  const again = await call<{ started: boolean; running: boolean; source: string }>("transcribe_start", { cut }, p.id);
  expect(again).toMatchObject({ started: true, running: false, source });
  await settled();
  await expect(why).toBeVisible();
  await expect(start).toBeEnabled();
  expect(errors).toEqual([]);
});
