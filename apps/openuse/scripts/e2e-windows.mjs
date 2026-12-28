/* global document, getComputedStyle, innerWidth, devicePixelRatio */
// Drives the installed app (its program replaced by the `drive-test` build) on a real Windows desktop and takes screenshots.
//   node e2e-windows.mjs <OpenUse.exe> <stand-in claude.exe> <output folder> <playwright-core folder>
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";

const [app, fake, out, playwright] = process.argv.slice(2).map((path) => resolve(path));
const { chromium } = createRequire(import.meta.url)(playwright);
mkdirSync(out, { recursive: true });
const data = join(process.env.APPDATA, "com.openuse.desktop");
mkdirSync(data, { recursive: true });
writeFileSync(join(data, "settings.json"), JSON.stringify({ claudePath: fake, theme: "dark" }));

const power = (script) => execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" });
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const desktop = (name) => power(`Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; $g=[Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($b.Location,[Drawing.Point]::Empty,$b.Size); $i.Save('${join(out, `${name}.png`)}')`);
const check = (good, text) => { console.log(`${good ? "PASS" : "FAIL"}  ${text}`); if (!good) process.exitCode = 1; };

const log = join(out, "claude.log");
const child = spawn(app, [], { env: { ...process.env, OPENUSE_FAKE_LOG: log }, stdio: ["ignore", "inherit", "inherit"] });
let browser;
try {
  for (let tries = 0; !browser && tries < 60; tries += 1) { await pause(500); browser = await chromium.connectOverCDP("http://127.0.0.1:9333").catch(() => undefined); }
  if (!browser) {
    console.log(`exit code ${child.exitCode}`);
    console.log(power("Get-CimInstance Win32_Process | Where-Object { $_.Name -match 'openuse|webview2' } | Group-Object Name | ForEach-Object { $_.Name + ' x' + $_.Count }; Get-Process openuse | Select-Object Id,Responding,CPU,MainWindowTitle | Format-List | Out-String"));
    throw new Error("the app did not open");
  }
  const pages = () => browser.contexts().flatMap((context) => context.pages());
  for (let tries = 0; pages().length < 2 && tries < 40; tries += 1) await pause(250);
  const main = pages().find((page) => !page.url().includes("#panel"));
  const panel = pages().find((page) => page.url().includes("#panel"));
  main.setDefaultTimeout(20_000);
  const problems = [];
  for (const page of [main, panel]) { page.on("pageerror", (error) => problems.push(error.message)); page.on("console", (message) => { if (message.type() === "error") problems.push(message.text()); }); }
  await main.getByText("Claude is ready").waitFor();
  await pause(800);
  const style = await main.evaluate(() => ({ classes: document.documentElement.className, html: getComputedStyle(document.documentElement).backgroundColor, sheet: getComputedStyle(document.querySelector(".sheet")).backgroundColor, accent: document.documentElement.style.getPropertyValue("--accent"), font: getComputedStyle(document.body).fontFamily, width: innerWidth, scale: devicePixelRatio }));
  console.log(style);
  desktop("1-dark");
  if (style.classes.includes("glass")) check(style.html === "rgba(0, 0, 0, 0)", "the page is transparent over the window material");

  const send = async (text) => { await main.waitForFunction(() => !document.querySelector(".square")); await main.locator(".composer textarea").fill(text); await main.keyboard.press("Enter"); };
  const finished = async (text) => { await main.waitForFunction((wanted) => !document.querySelector(".square") && [...document.querySelectorAll(".task")].at(-1)?.textContent.includes(wanted), text, { timeout: 40_000 }); };

  let started = Date.now();
  await send("Write a greeting in Notepad");
  await pause(900);
  desktop("2-working");
  await finished("Notepad shows the greeting");
  check(true, `typed into the real Notepad and saw the result (${((Date.now() - started) / 1000).toFixed(1)} s)`);
  await pause(600);
  desktop("3-finished");
  await panel.screenshot({ path: join(out, "4-panel.png"), omitBackground: true }).catch(() => undefined);
  await panel.getByRole("button", { name: "Show" }).click();
  await pause(900);
  desktop("5-result");

  await send("open Paint for me and draw");
  await panel.getByRole("button", { name: "Don’t allow" }).waitFor();
  await pause(300);
  await panel.screenshot({ path: join(out, "6-question.png"), omitBackground: true }).catch(() => undefined);
  await panel.getByRole("button", { name: "Don’t allow" }).click();
  await finished("You said no");
  check(!power("(Get-Process mspaint -ErrorAction SilentlyContinue).Count").trim().match(/[1-9]/), "a refused app is not opened");

  await send("take a picture");
  await finished("The picture arrived");
  check(true, "a picture of the window reached Claude");

  await send("wait for a long time");
  await main.locator(".square").waitFor({ state: "attached" });
  await pause(1500);
  started = Date.now();
  power("$w=New-Object -ComObject WScript.Shell; $w.SendKeys('{ESC}'); Start-Sleep -Milliseconds 120; $w.SendKeys('{ESC}')");
  await finished("Stopped");
  check(true, `Esc twice stopped it (${((Date.now() - started) / 1000).toFixed(1)} s with starting PowerShell)`);
  await pause(900);
  // The yellow border Windows draws around a captured screen.
  const corner = power("Add-Type -AssemblyName System.Drawing; $i=New-Object Drawing.Bitmap 1,1; [Drawing.Graphics]::FromImage($i).CopyFromScreen(1,300,0,0,$i.Size); $c=$i.GetPixel(0,0); \"$($c.R) $($c.G) $($c.B)\"").trim().split(" ").map(Number);
  check(!(corner[0] > 200 && corner[1] > 160 && corner[2] < 90), `no capture border is left (${corner})`);
  check(await main.evaluate(() => document.visibilityState) === "visible", "the main window came back");

  await main.locator(".status button").click();
  await pause(700);
  desktop("7-settings");
  await main.getByRole("radio", { name: "Light", exact: true }).click();
  await pause(900);
  desktop("8-light");
  await main.getByRole("radio", { name: "Acrylic" }).click();
  await pause(700);
  desktop("9-acrylic");
  await main.getByRole("radio", { name: "Mica" }).click();
  await main.getByRole("button", { name: "Back" }).click();
  await pause(500);
  await main.locator(".row").first().click({ button: "right" });
  await pause(400);
  desktop("10-menu");
  await main.keyboard.press("Escape");
  await main.locator(".row").first().click({ button: "right" });
  await main.getByRole("menuitem", { name: "Delete" }).click();
  await pause(600);
  desktop("11-dialog");
  await main.getByRole("button", { name: "Cancel" }).click();
  await main.locator(".caption button").nth(1).click();
  await pause(700);
  desktop("12-maximized");
  const saved = JSON.parse(readFileSync(join(data, "threads.json"), "utf8"));
  check(saved.threads[0].tasks.length === 4 && saved.threads[0].tasks[0].status === "done", "the session is saved");
  check(problems.length === 0, `no errors in the pages ${problems.join(" | ")}`);
} catch (error) {
  desktop("failure");
  for (const page of browser?.contexts().flatMap((context) => context.pages()) ?? []) console.log(`${page.url()}: ${(await page.locator("body").innerText().catch(() => "")).replaceAll("\n", " | ").slice(-700)}`);
  check(false, String(error));
} finally {
  try { console.log(readFileSync(log, "utf8").slice(0, 6000)); } catch { /* it never got that far */ }
  await browser?.close().catch(() => undefined);
  child.kill();
  power("Get-Process notepad,OpenUse -ErrorAction SilentlyContinue | Stop-Process -Force; exit 0");
}
process.exit(process.exitCode ?? 0);
