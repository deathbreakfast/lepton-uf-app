import { test, expect, clickTestId, waitForAppReady } from "./fixtures";
import type { Page } from "@playwright/test";

const PASSWORD = "CorrectHorseBattery1!";

const input = (page: Page, key: string) =>
  page.getByTestId(`profile-contact-${key}`).locator("input");
const share = (page: Page, key: string) =>
  page.getByTestId(`profile-contact-${key}-share`).locator("select");
const badge = (page: Page, key: string) =>
  page.getByTestId(`profile-contact-${key}-badge`);

async function openProfile(page: Page) {
  await expect(page).toHaveURL(/\/user\/profile/, { timeout: 60_000 });
  await waitForAppReady(page);
  await expect(page.getByTestId("profile-contact")).toBeVisible({
    timeout: 60_000,
  });
}

async function reloadProfile(page: Page) {
  // Warm re-nav: a cold `page.goto("/user/profile")` SSR-boots without the session.
  await page.goto("/");
  await waitForAppReady(page);
  await page.getByTestId("user-avatar").click();
  await page.getByTestId("user-menu-profile").click();
  await openProfile(page);
}

test.describe("pw-profile-contact", () => {
  test("pw-profile-contact-default-not-shared-happy", async ({ page, auth }) => {
    const email = `contact-default-${Date.now()}@example.com`;
    await auth.signIn({ email, password: PASSWORD, referer: "/user/profile" });
    await openProfile(page);

    // Nothing added yet: every field is empty and defaults to Only me.
    for (const key of ["email", "phone", "chat"]) {
      await expect(input(page, key)).toHaveValue("");
      await expect(share(page, key)).toHaveValue("owner");
    }

    // Add values without touching the share selects: they stay owner-only.
    await input(page, "email").fill("ada@example.com");
    await input(page, "phone").fill("+1 555 010 0162");
    await input(page, "chat").fill("@ada:chat.example.test");
    await clickTestId(page, "profile-contact-save");
    await expect(page.getByTestId("profile-contact-success")).toBeVisible({
      timeout: 30_000,
    });

    await reloadProfile(page);
    for (const key of ["email", "phone", "chat"]) {
      await expect(share(page, key)).toHaveValue("owner");
      await expect(badge(page, key)).toContainText("Only me");
    }
  });

  test("pw-profile-contact-add-and-share-happy", async ({ page, auth }) => {
    const email = `contact-share-${Date.now()}@example.com`;
    await auth.signIn({ email, password: PASSWORD, referer: "/user/profile" });
    await openProfile(page);

    await input(page, "email").fill("grace@example.com");
    await share(page, "email").selectOption("signed_in");
    await input(page, "phone").fill("+1 (555) 010-0162");
    await share(page, "phone").selectOption("signed_in");
    await input(page, "chat").fill("@grace on Matrix");
    await share(page, "chat").selectOption("signed_in");
    await clickTestId(page, "profile-contact-save");
    await expect(page.getByTestId("profile-contact-success")).toBeVisible({
      timeout: 30_000,
    });

    await reloadProfile(page);
    await expect(input(page, "email")).toHaveValue("grace@example.com");
    await expect(input(page, "phone")).toHaveValue("+15550100162");
    await expect(input(page, "chat")).toHaveValue("@grace on Matrix");
    for (const key of ["email", "phone", "chat"]) {
      await expect(share(page, key)).toHaveValue("signed_in");
      await expect(badge(page, key)).toContainText("Signed-in people");
    }

    // Clearing a field and saving removes it and resets its share.
    await input(page, "phone").fill("");
    await clickTestId(page, "profile-contact-save");
    await expect(page.getByTestId("profile-contact-success")).toBeVisible({
      timeout: 30_000,
    });
    await reloadProfile(page);
    await expect(input(page, "phone")).toHaveValue("");
    await expect(share(page, "phone")).toHaveValue("owner");
    await expect(input(page, "email")).toHaveValue("grace@example.com");
  });

  test("pw-profile-contact-invalid-sad", async ({ page, auth }) => {
    const email = `contact-bad-${Date.now()}@example.com`;
    await auth.signIn({ email, password: PASSWORD, referer: "/user/profile" });
    await openProfile(page);

    await input(page, "email").fill("not-an-email");
    await clickTestId(page, "profile-contact-save");
    await expect(page.getByTestId("profile-contact-error")).toContainText(
      /Enter an email address/i,
      { timeout: 30_000 },
    );

    await input(page, "email").fill("");
    await input(page, "phone").fill("555 010 0162");
    await clickTestId(page, "profile-contact-save");
    await expect(page.getByTestId("profile-contact-error")).toContainText(
      /7 to 15 digits/i,
      { timeout: 30_000 },
    );

    // Nothing was saved.
    await reloadProfile(page);
    await expect(input(page, "email")).toHaveValue("");
    await expect(input(page, "phone")).toHaveValue("");
  });
});
