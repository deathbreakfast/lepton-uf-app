/**
 * Your tokens (`/user/tokens`): personal tokens made in Lepton, which act as the person
 * through the APIs they tick, and the scoped service user token form.
 *
 * The lab host registers four APIs a token can call (Magnon read and change, Spectra read,
 * Files read) and a bearer route that needs Magnon read.
 */
import { test, expect, waitForAppReady } from "./fixtures";
import { FreshCodes } from "./helpers/fresh_totp";
import {
  PASSWORD,
  answerStepUp,
  expectNoA11yViolations,
  seedServiceUsers,
  serviceUserLab,
  uniqueEmail,
  useDarkMode,
} from "./helpers/service-users";

type Page = import("@playwright/test").Page;

const DESKTOP = { width: 1280, height: 720 };
const PHONE = { width: 390, height: 844 };

async function openTokens(page: Page) {
  await page.goto("/user/tokens");
  await waitForAppReady(page);
  await expect(page.getByTestId("your-tokens-page")).toBeVisible({ timeout: 60_000 });
}

/** The page fits the viewport's width and passes axe. */
async function expectCleanLook(page: Page, label: string) {
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow, `${label} scrolls sideways`).toBeLessThanOrEqual(0);
  await expectNoA11yViolations(page, label);
}

test.describe("pw-tokens", () => {
  test("pw-tokens-create-and-revoke-happy", async ({ page, request, auth }) => {
    const { totp_secret } = await auth.signInWithTotp({
      email: uniqueEmail("tokens"),
      password: PASSWORD,
      referer: "/user/tokens",
    });
    const codes = new FreshCodes(totp_secret);
    await openTokens(page);
    await expect(page.getByTestId("nav-user-tokens")).toHaveCount(1);
    await expect(page.getByTestId("your-tokens-empty")).toContainText("No personal tokens yet", {
      timeout: 30_000,
    });
    const create = page.getByTestId("your-tokens-create").getByRole("button");
    await expect(create).toBeDisabled();

    await page.getByTestId("your-tokens-label").locator("input").fill("Laptop CLI");
    await page.getByTestId("your-tokens-scope-magnon:read").getByRole("checkbox").check();
    await page.getByTestId("your-tokens-scope-magnon:write").getByRole("checkbox").check();
    await page.getByTestId("your-tokens-ttl").getByRole("radio", { name: "90 days" }).check();
    await create.click();
    await answerStepUp(page, await codes.next());

    // Shown once, with what it is.
    const reveal = page.getByTestId("your-tokens-reveal");
    await expect(reveal).toContainText("Token for you: Laptop CLI", { timeout: 30_000 });
    await expect(reveal).toContainText("Copy this token now. You won't see it again.");
    await expect(reveal).toContainText("Personal · acts as you");
    await expect(reveal).toContainText("Magnon change");
    const secret = (await page.getByTestId("your-tokens-secret").innerText()).trim();
    expect(secret).toMatch(/^lptk_/);
    await expectCleanLook(page, "personal token reveal");

    // The token works as the person on a route that needs Magnon read.
    const call = await request.get("/api/test/bearer/magnon", {
      headers: { authorization: `Bearer ${secret}` },
    });
    expect(call.status()).toBe(200);

    await page.getByTestId("your-tokens-done").getByRole("button").click();
    await expect(page.getByTestId("your-tokens-reveal")).toHaveCount(0);
    const table = page.getByTestId("your-tokens-table");
    await expect(table).toContainText("Laptop CLI", { timeout: 30_000 });
    await expect(table).toContainText("Active");
    expect(await page.content()).not.toContain(secret);

    // Revoke asks first, then the token stops working.
    await page.getByTestId("your-tokens-revoke-Laptop CLI").getByRole("button").click();
    await expect(page.getByTestId("your-tokens-revoke-confirm")).toContainText(
      "It stops working straight away.",
    );
    await expect(page.getByRole("dialog")).toContainText("Revoke “Laptop CLI”?");
    await page.getByTestId("your-tokens-revoke-submit").getByRole("button").click();
    await expect(table).toContainText("Revoked", { timeout: 30_000 });
    await expect(page.getByTestId("your-tokens-revoke-Laptop CLI")).toHaveCount(0);
    const after = await request.get("/api/test/bearer/magnon", {
      headers: { authorization: `Bearer ${secret}` },
    });
    expect(after.status()).toBe(401);
  });

  test("pw-tokens-wrong-code-sad", async ({ page, auth }) => {
    await auth.signInWithTotp({ email: uniqueEmail("tokbad"), password: PASSWORD, referer: "/user/tokens" });
    await openTokens(page);
    await page.getByTestId("your-tokens-label").locator("input").fill("Bad code");
    await page.getByTestId("your-tokens-scope-magnon:read").getByRole("checkbox").check();
    await page.getByTestId("your-tokens-create").getByRole("button").click();
    await answerStepUp(page, "000000");
    await expect(page.getByTestId("step-up-dialog")).toBeVisible();
    await expect(page.getByTestId("your-tokens-reveal")).toHaveCount(0);
  });

  test("pw-tokens-phone-and-dark-happy", async ({ page, auth }) => {
    await auth.signIn({ email: uniqueEmail("tokphone"), password: PASSWORD, referer: "/user/tokens" });
    for (const look of ["phone", "desktop-dark"] as const) {
      await page.setViewportSize(look === "phone" ? PHONE : DESKTOP);
      if (look === "desktop-dark") {
        await useDarkMode(page);
      }
      await openTokens(page);
      await expect(page.getByTestId("your-tokens-empty")).toBeVisible({ timeout: 30_000 });
      // Unticking the last API says why Create stays off.
      const magnon = page.getByTestId("your-tokens-scope-magnon:read").getByRole("checkbox");
      await magnon.check();
      await magnon.uncheck();
      await expect(page.getByTestId("your-tokens-scope-none")).toContainText(
        "Tick at least one API it can call.",
      );
      await expectCleanLook(page, `your tokens (${look})`);
    }
  });

  test("pw-service-user-token-scopes-happy", async ({ page, request, auth }) => {
    const email = uniqueEmail("sutok");
    const { totp_secret } = await auth.signInWithTotp({
      email,
      password: PASSWORD,
      referer: "/user/account-settings",
    });
    await serviceUserLab(request, { action: "join_creators", email });
    const codes = new FreshCodes(totp_secret);
    const [su] = await seedServiceUsers(request, email, `sutok${Date.now()}`, 1);
    await page.goto(`/user/service-users/${su.id}/token`);
    await waitForAppReady(page);
    await expect(page.getByTestId("service-user-token-page")).toBeVisible({ timeout: 60_000 });
    await expect(page.getByTestId("service-user-token-can-do")).toContainText(`What @${su.handle} can do`);
    await page.getByTestId("service-user-token-label").locator("input").fill("Nightly CI");
    await page.getByTestId("service-user-token-scope-magnon:read").getByRole("checkbox").check();
    await page.getByTestId("service-user-token-submit").getByRole("button").click();
    await answerStepUp(page, await codes.next());

    const reveal = page.getByTestId("service-user-token-reveal");
    await expect(reveal).toContainText(`Token for @${su.handle}`, { timeout: 30_000 });
    await expect(page.getByTestId("service-user-token-summary")).toContainText(
      `It can call Magnon read as @${su.handle}, and expires on`,
    );
    await expect(reveal).toContainText("Made by hand");
    const secret = (await page.getByTestId("service-user-token-secret").innerText()).trim();
    const call = await request.get("/api/test/bearer/magnon", {
      headers: { authorization: `Bearer ${secret}` },
    });
    expect(call.status()).toBe(200);

    // The service user's page lists it with its kind and API.
    await page.goto(`/user/service-users/${su.id}`);
    await waitForAppReady(page);
    const tokens = page.getByTestId("service-user-detail-tokens");
    await expect(tokens).toContainText("Tokens (1 of 10)", { timeout: 60_000 });
    await expect(tokens).toContainText("Nightly CI");
    await expect(tokens).toContainText("Made by hand");
    await expect(tokens).toContainText("Magnon read");
  });
});
