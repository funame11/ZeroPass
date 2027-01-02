// End-to-end test of the desktop application: drives the real program
// (target/<profile>/zeropass), which starts the real vault daemon, through
// the webview's debugging protocol. Windows only (WebView2).
//
//   cd apps/desktop && npm run build && cargo build -p zeropass-desktop -p zp-vaultd -p zp-keyagent -p zp-syncd -p zp-cli
//   node e2e/app.e2e.mjs [--release]
//
// The vault is a new file in a temporary directory, protected by the
// development-only software key store (no Windows Hello prompt), and the
// daemon is stopped at the end.

import { mkdirSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { expect, failed, finish, launch, shot as picture, step } from "./harness.mjs";

const PASSWORD = "correct horse battery staple";
const NEW_PASSWORD = "a different long passphrase";
// The RFC 6238 SHA-1 test secret.
const TOTP_URI =
  "otpauth://totp/Example:alice?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Example";

const dir = mkdtempSync(join(tmpdir(), "zeropass-e2e-"));
// In directories of their own: what ZeroPass remembers about the backups of a
// vault lies beside the vault's directory.
const vault = join(dir, "first", "Vault", "e2e.zpvault");
const restoredVault = join(dir, "second", "Vault", "e2e.zpvault");
const backups = join(dir, "backups");
for (const made of [join(vault, ".."), join(restoredVault, ".."), backups]) mkdirSync(made, { recursive: true });
// The file dialogs cannot be used from here: this folder is chosen.
process.env.ZEROPASS_E2E_BACKUPS = backups;
let recoveryKey = "";

/** Writes the recovery key down: enters the two groups the page asks for. */
async function confirmKey(page, button, key) {
  await button("I have written it down").click();
  const groups = key.trim().split("-");
  const inputs = page.locator(".groups label");
  for (let index = 0; index < 2; index += 1) {
    const label = (await inputs.nth(index).locator("span").textContent()) ?? "";
    const group = Number(label.replace("Group ", "")) - 1;
    await inputs.nth(index).locator("input").fill(groups[group].toLowerCase());
  }
  await button("Confirm").click();
}

let app;
try {
  app = await launch(vault, join(dir, "webview"));
  const { page, button } = app;
  const consoleProblems = app.problems;
  const shot = (name) => picture(page, name);

  await step("a new vault is offered", async () => {
    await page.getByRole("heading", { name: "Create your vault" }).waitFor();
    await shot("1-create");
  });

  await step("a short master password is refused", async () => {
    await page.getByLabel("Master password", { exact: true }).fill("short");
    await page.getByText("Use at least 12 characters").waitFor();
    expect(await button("Create vault").isDisabled(), "Create vault is enabled");
  });

  await step("the vault is created and open", async () => {
    await page.getByLabel("Master password", { exact: true }).fill(PASSWORD);
    await page.getByLabel("Repeat the master password").fill(PASSWORD);
    await button("Create vault").click();
    // A new vault begins with the first steps.
    await page.getByRole("heading", { name: "Make sure you can get it back" }).waitFor();
    await page.getByRole("button", { name: /^Finish setup/ }).getByText("1 of 4").waitFor();
    await shot("1-setup");
  });

  await step("a recovery kit is made and its key shown once", async () => {
    // The first step leads to the settings, where the kit is made.
    await button("Make a recovery kit").click();
    await page.getByRole("heading", { name: "Settings" }).waitFor();
    await page.getByText("This vault has no recovery kit yet.").waitFor();
    await button("Make a recovery kit").click();
    recoveryKey = (await page.getByLabel("recovery key").textContent()) ?? "";
    expect(recoveryKey.trim().split("-").length === 11, `recovery key looks wrong: ${recoveryKey}`);
    // What is not on the paper is noticed.
    await button("I have written it down").click();
    for (const input of await page.locator(".groups input").all()) await input.fill("ZZZZZ");
    await button("Confirm").click();
    await page.getByText("That is not what the recovery key says.").waitFor();
    await button("Show the key again").click();
    await confirmKey(page, button, recoveryKey);
    await page.getByText("The recovery key on your paper is right.").waitFor();
    await page.getByText("This vault has a recovery kit, made on").waitFor();
    await page.getByRole("button", { name: /^Finish setup/ }).getByText("2 of 4").waitFor();
  });

  let generated = "";
  await step("a login is added with a generated password", async () => {
    await page.getByRole("button", { name: /^Logins/ }).click();
    await page.getByTitle("New login").click();
    await page.getByLabel("Title").fill("Example Bank");
    await page.getByLabel("User name or e-mail").fill("alice@example.com");
    await button("Generate…").click();
    await page.waitForFunction(() => (document.querySelector("output.password")?.textContent ?? "").length === 20);
    generated = (await page.locator("output.password").textContent()) ?? "";
    expect(generated.length === 20, `generated password has length ${generated.length}`);
    await button("Use this password").click();
    await page.getByLabel("Websites (one per line)").fill("https://bank.example.com/login\n");
    await button("Save").click();
    await page.getByRole("heading", { name: "Example Bank" }).waitFor();
    await shot("2-login");
  });

  await step("the password is hidden until shown", async () => {
    expect(
      !(await page.content()).includes(generated),
      "the password is in the page before it is shown",
    );
    await button("Show password").click();
    await page.getByText(generated, { exact: true }).waitFor();
    await button("Hide password").click();
  });

  await step("the password is copied without passing through the page", async () => {
    await page.getByRole("button", { name: "Copy" }).nth(1).click();
    // As for the clipboard tests of zp-clipboard: only where this process may
    // use the clipboard (CI sets the variable; some shells cannot).
    if (process.env.ZEROPASS_TEST_CLIPBOARD === "1") {
      await page.getByRole("button", { name: "Copied" }).waitFor();
      await page.getByText("Password copied.").waitFor();
    } else {
      await page
        .getByRole("button", { name: "Copied" })
        .or(page.locator("p.notice.error"))
        .first()
        .waitFor();
      if (await page.locator("p.notice.error").count()) {
        console.log("  (the clipboard is not available here; set ZEROPASS_TEST_CLIPBOARD=1 to require it)");
        await page.getByRole("button", { name: /^Logins/ }).click();
        await page.locator("ul.items").getByText("Example Bank").click();
      }
    }
  });

  await step("editing keeps the password the user did not change", async () => {
    await button("Edit").click();
    await page.getByLabel("Title").fill("Example Bank (main)");
    await button("Save").click();
    await page.getByRole("heading", { name: "Example Bank (main)" }).waitFor();
    await button("Show password").click();
    await page.getByText(generated, { exact: true }).waitFor();
    await button("Hide password").click();
  });

  await step("search narrows the list", async () => {
    await page.getByTitle("New login").click();
    await page.getByLabel("Title").fill("Mail");
    await page.locator("input[type=password]").fill("mail password 123");
    await button("Save").click();
    await page.getByRole("heading", { name: "Mail" }).waitFor();
    const list = page.locator("ul.items li");
    expect((await list.count()) === 2, "two logins are listed");
    await page.getByLabel("Search").fill("bank");
    await page.waitForFunction(() => document.querySelectorAll("ul.items li").length === 1);
    await page.getByLabel("Search").fill("");
  });

  await step("a secure note is added", async () => {
    await page.getByRole("button", { name: /^Secure notes/ }).click();
    await page.getByTitle("New secure note").click();
    await page.getByLabel("Title").fill("Wi-Fi");
    await page.getByLabel("Text").fill("network: home\npassphrase: purple monkey dishwasher");
    await button("Save").click();
    await page.getByText("passphrase: purple monkey dishwasher").waitFor();
    await shot("3-note");
  });

  await step("one-time codes show only after unlocking their domain", async () => {
    await page.getByRole("button", { name: /^One-time codes/ }).click();
    // Creating the vault and the recovery kit unlocked every domain (one
    // minute for this one): lock it, so that showing the codes unlocks it.
    const hide = button("Lock codes");
    await hide.or(button("Show one-time codes")).first().waitFor();
    if (await hide.isVisible()) await hide.click();
    await button("Show one-time codes").click();
    await button("Add a code").click();
    await page.getByLabel("Setup key as an otpauth:// address").fill(TOTP_URI);
    await page.getByLabel("Belongs to the login (optional)").selectOption({ label: "Example Bank (main) (alice@example.com)" });
    await page.locator("form.add").getByRole("button", { name: "Add", exact: true }).click();
    const code = page.getByLabel("current code");
    await code.waitFor();
    const text = (await code.textContent())?.replace(/\s/g, "") ?? "";
    expect(/^\d{6}$/.test(text), `the code is ${text}`);
    await shot("4-codes");
  });

  await step("passkeys show only after unlocking their domain", async () => {
    await page.getByRole("button", { name: /^Passkeys/ }).click();
    const hide = button("Lock passkeys");
    await hide.or(button("Show passkeys")).first().waitFor();
    if (await hide.isVisible()) await hide.click();
    await button("Show passkeys").click();
    await page.getByText("No passkeys yet.").waitFor();
    await button("Lock passkeys").click();
    await button("Show passkeys").waitFor();
  });

  await step("the generator follows its options", async () => {
    await page.getByRole("button", { name: /^Password generator/ }).click();
    await page.getByLabel("a–z", { exact: true }).uncheck();
    await page.getByLabel("A–Z", { exact: true }).uncheck();
    await page.getByLabel("!#$%").uncheck();
    await page.waitForFunction(() => /^\d+$/.test(document.querySelector("output.password")?.textContent ?? ""));
  });

  await step("the master password is changed", async () => {
    await page.getByRole("button", { name: /^Settings/ }).click();
    await page.getByLabel("Current master password").fill(PASSWORD);
    await page.getByLabel(/^New master password/).fill(NEW_PASSWORD);
    await page.getByLabel("Repeat the new master password").fill(NEW_PASSWORD);
    await shot("5-settings");
    await button("Change master password").click();
    // The password domain locks with the change.
    await page.getByRole("heading", { name: "ZeroPass is locked" }).waitFor();
  });

  await step("a wrong password does not unlock, the new one does", async () => {
    await page.getByLabel("Master password").fill(PASSWORD);
    await button("Unlock").click();
    await page.getByText("That is not the master password.").waitFor();
    await page.getByLabel("Master password").fill(NEW_PASSWORD);
    await button("Unlock").click();
    await page.getByRole("button", { name: /^Logins/ }).waitFor();
  });

  await step("the keyboard opens a new login and locks the vault", async () => {
    await page.keyboard.press("Control+n");
    await page.getByRole("heading", { name: "New login" }).waitFor();
    await button("Cancel").click();
    await page.keyboard.press("Control+l");
    await page.getByRole("heading", { name: "ZeroPass is locked" }).waitFor();
    await shot("5-locked");
    await page.getByLabel("Master password").fill(NEW_PASSWORD);
    await button("Unlock").click();
    await page.locator("ul.items").getByText("Mail", { exact: true }).waitFor();
    // No folder for backups yet: the first steps are still offered.
    await page.getByRole("button", { name: /^Finish setup/ }).getByText("3 of 4").waitFor();
  });

  await step("a login is deleted after asking once more", async () => {
    await page.locator("ul.items").getByText("Mail", { exact: true }).click();
    await button("More for Mail").click();
    await button("Delete").click();
    await page.getByText("Delete it for good?").waitFor();
    await page.locator(".ask").getByRole("button", { name: "Delete" }).click();
    await page.waitForFunction(() => document.querySelectorAll("ul.items li").length === 1);
  });

  await step("a backup is made in the chosen folder", async () => {
    await page.getByRole("button", { name: /^Settings/ }).click();
    await button("Choose a folder…").click();
    await page.getByText("Backed up to").waitFor();
    await page.getByText("(nothing changed since)").waitFor();
    await page.getByRole("button", { name: /^Finish setup/ }).waitFor({ state: "detached" });
    const files = readdirSync(backups);
    expect(files.length === 1 && files[0].endsWith(".zpbackup"), `backups: ${files}`);
    await shot("5-backup");
  });

  await step("the recovery kit is checked against the backup", async () => {
    await button("Check my recovery kit…").click();
    await button("Choose a backup file…").click();
    await page.getByLabel("Recovery key (from the paper)").fill("not a recovery key");
    await button("Open the backup").click();
    await page.getByRole("alert").waitFor();
    await page.getByLabel("Recovery key (from the paper)").fill(recoveryKey);
    await button("Open the backup").click();
    await page.getByText("The recovery key opens this backup.").waitFor();
    // A login and a note.
    await page.getByText("Logins and secure notes: 2").waitFor();
    await button("Close").click();
  });

  await step("locking returns to the unlock screen", async () => {
    await button("Lock").click();
    await page.getByRole("heading", { name: "ZeroPass is locked" }).waitFor();
  });

  await step("a forgotten master password is set anew with the recovery key", async () => {
    await button("I forgot the master password").click();
    await page.getByLabel("Recovery key", { exact: true }).fill(recoveryKey);
    await page.getByLabel(/^New master password/).fill(PASSWORD);
    await page.getByLabel("Repeat the new master password").fill(PASSWORD);
    await button("Set the password").click();
    await page.locator("ul.items").getByText("Example Bank").waitFor();
  });

  await step("the page reported no errors (CSP or otherwise)", async () => {
    expect(consoleProblems.length === 0, consoleProblems.join("\n"));
  });
  await app.close();
  app = undefined;

  // Another computer: only the backup and the paper are there.
  app = await launch(restoredVault, join(dir, "webview-restored"));
  const second = app.page;
  const press = app.button;

  await step("the vault is restored from the backup", async () => {
    await press("Restore from a backup").click();
    await press("Choose a backup file…").click();
    await second.getByLabel("Recovery key (from the paper)").fill(recoveryKey);
    await press("Open the backup").click();
    await second.getByText("The recovery key opens this backup.").waitFor();
    await picture(second, "6-restore");
    await second.getByLabel("This device's name").fill("Second PC");
    await second.getByLabel(/^New master password/).fill(NEW_PASSWORD);
    await second.getByLabel("Repeat the master password").fill(NEW_PASSWORD);
    await second.getByRole("button", { name: "Restore", exact: true }).click();
    await second.locator("ul.items").getByText("Example Bank").waitFor();
    await second.getByRole("button", { name: /^Settings/ }).click();
    await second.getByText("This vault has a recovery kit, made on").waitFor();
    expect(app.problems.length === 0, app.problems.join("\n"));
  });
} catch (error) {
  failed(error);
} finally {
  await app?.close();
  // A daemon that is still ending holds its files for a moment (Windows:
  // EPERM, EBUSY); rmSync retries those.
  await sleep(500);
  rmSync(dir, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}
finish();
