/**
 * Device sign-in (`/auth/device`), the Devices card on a service user's page, and Settings >
 * Devices (`/user/devices`).
 *
 * The lab host mounts Lepton's device routes (`POST /auth/device/code` and
 * `/auth/device/token`), so these tests play the device with `request` the way
 * `uf login --device` does, and a bearer route (`/api/test/bearer/magnon`) shows whether a
 * device's token still works.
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
type Request = import("@playwright/test").APIRequestContext;
type Auth = {
  signIn: (o: { email: string; password: string; referer?: string }) => Promise<void>;
  signInWithTotp: (o: {
    email: string;
    password: string;
    referer?: string;
  }) => Promise<{ totp_secret: string }>;
};

const GRANT = "urn:ietf:params:oauth:grant-type:device_code";
const DESKTOP = { width: 1280, height: 720 };
const PHONE = { width: 390, height: 844 };

/** Signed-in service user creator with an authenticator. */
async function asOwner(request: Request, auth: Auth, label: string) {
  const email = uniqueEmail(label);
  const { totp_secret } = await auth.signInWithTotp({
    email,
    password: PASSWORD,
    referer: "/user/account-settings",
  });
  await serviceUserLab(request, { action: "join_creators", email });
  return { email, codes: new FreshCodes(totp_secret) };
}

/** Start a sign-in the way the CLI does; returns the device and user codes. */
async function startDevice(request: Request, deviceName: string, scope = "magnon:read") {
  const res = await request.post("/auth/device/code", {
    form: { client_id: "uf CLI 0.4", device_name: deviceName, scope },
    headers: { "user-agent": "uf/0.4 (Linux)", "x-forwarded-for": "203.0.113.24" },
  });
  expect(res.status(), await res.text()).toBe(200);
  const body = await res.json();
  return { deviceCode: body.device_code as string, userCode: body.user_code as string };
}

/** Poll for the device's token. */
async function poll(request: Request, deviceCode: string) {
  const res = await request.post("/auth/device/token", {
    form: { grant_type: GRANT, device_code: deviceCode },
  });
  return { status: res.status(), body: await res.json() };
}

/** Status of a bearer call with `token` on a route that needs Magnon read. */
async function bearerStatus(request: Request, token: string) {
  const res = await request.get("/api/test/bearer/magnon", {
    headers: { authorization: `Bearer ${token}` },
  });
  return res.status();
}

/** Page errors and console errors seen during the current test, printed when it fails. */
let pageProblems: string[] = [];

test.beforeEach(async ({ page }) => {
  pageProblems = [];
  page.on("pageerror", (e) => pageProblems.push(`pageerror: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() === "error") {
      pageProblems.push(`console: ${m.text()}`);
    }
  });
});

test.afterEach(async ({}, testInfo) => {
  if (testInfo.status !== testInfo.expectedStatus && pageProblems.length > 0) {
    console.log(`page problems in ${testInfo.title}:\n${pageProblems.join("\n")}`);
  }
});

/** Open the device page with the code filled in, and continue to the confirm step. */
async function openConfirm(page: Page, userCode: string) {
  await page.goto(`/auth/device?user_code=${encodeURIComponent(userCode)}`);
  await waitForAppReady(page);
  await expect(page.getByTestId("device-enter")).toBeVisible({ timeout: 60_000 });
  await expect(page.getByTestId("device-code").locator("input")).toHaveValue(userCode);
  const lookup = page
    .waitForResponse((r) => r.url().includes("lookup_device_request"), { timeout: 30_000 })
    .catch(() => null);
  await page.getByTestId("device-continue").getByRole("button").click();
  const res = await lookup;
  if (res) {
    pageProblems.push(`lookup ${res.status()}: ${(await res.text()).slice(0, 300)}`);
  } else {
    pageProblems.push("lookup: no response within 30 s");
  }
  await expect(page.getByTestId("device-confirm")).toBeVisible({ timeout: 30_000 });
}

/** Allow on the confirm step and answer the authenticator step. */
async function allow(page: Page, codes: FreshCodes) {
  await page.getByTestId("device-allow").getByRole("button").click();
  await answerStepUp(page, await codes.next());
  await expect(page.getByTestId("device-approved")).toBeVisible({ timeout: 30_000 });
}

/** Allow a device as `handle` through the page; returns its device code. */
async function signInAs(page: Page, request: Request, codes: FreshCodes, handle: string, name: string) {
  const { deviceCode, userCode } = await startDevice(request, name);
  await openConfirm(page, userCode);
  await page.getByTestId(`device-pick-${handle}`).getByRole("radio").check();
  await allow(page, codes);
  return deviceCode;
}

async function openDetail(page: Page, serviceUserId: string) {
  await page.goto(`/user/service-users/${serviceUserId}`);
  await waitForAppReady(page);
  await expect(page.getByTestId("service-user-detail-devices")).toBeVisible({ timeout: 60_000 });
}

/** The page fits the viewport's width and passes axe. */
async function expectCleanLook(page: Page, label: string) {
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow, `${label} scrolls sideways`).toBeLessThanOrEqual(0);
  await expectNoA11yViolations(page, label);
}

test.describe("pw-devices", () => {
  test("pw-device-signin-new-service-user-happy", async ({ page, request, auth }) => {
    // Mei signs in the uf CLI on her laptop as a new service user made for it.
    const { codes } = await asOwner(request, auth, "devnew");
    const name = `laptop-${Date.now()}`;
    const { deviceCode, userCode } = await startDevice(request, name);

    const pending = await poll(request, deviceCode);
    expect(pending.body.error).toBe("authorization_pending");

    await openConfirm(page, userCode);
    await expect(page.getByTestId("device-fact-device")).toContainText(`uf CLI 0.4 on ${name}`);
    await expect(page.getByTestId("device-fact-from")).toContainText("Linux · 203.0.113.24");
    await expect(page.getByTestId("device-fact-code")).toContainText(userCode);
    // No service users yet: the only choice is a new one, named after the device.
    await expect(page.getByTestId("device-pick-new").getByRole("radio")).toBeChecked();
    await expect(page.getByTestId("device-new-handle").locator("input")).toHaveValue(name);
    await expect(page.getByTestId("device-new-handle-check")).toContainText(`@${name} is free.`, {
      timeout: 30_000,
    });
    // The API the CLI asked for starts ticked.
    await expect(page.getByTestId("device-scope-magnon:read").getByRole("checkbox")).toBeChecked();
    await expect(page.getByTestId("device-scope-files:read").getByRole("checkbox")).not.toBeChecked();
    await expect(page.getByTestId("device-confirm")).toContainText("It never gets your own access");
    await expectCleanLook(page, "device confirm");

    await page.getByTestId("device-allow").getByRole("button").click();
    const stepUp = page.getByTestId("step-up-dialog");
    await expect(stepUp).toContainText(`sign in uf CLI 0.4 on ${name} as @${name}`, { timeout: 30_000 });
    await answerStepUp(page, await codes.next());
    const approved = page.getByTestId("device-approved");
    await expect(approved).toContainText(`uf CLI 0.4 on ${name} is signed in as @${name}.`, {
      timeout: 30_000,
    });
    await expect(approved).toContainText("It can call Magnon");
    await expect(approved).toContainText("for 90 days");

    // Collecting the token is covered by pw-device-token-collect-happy.

    // Settings > Devices lists it, and the row opens the service user's page.
    await page.getByTestId("device-open-devices").getByRole("link").click();
    await expect(page.getByTestId("signed-in-devices-page")).toBeVisible({ timeout: 60_000 });
    const row = page.getByTestId(`signed-in-devices-row-${name}`);
    await expect(row).toBeVisible({ timeout: 30_000 });
    await expect(page.getByTestId("signed-in-devices-table")).toContainText(`@${name}`);
    await row.click();
    await expect(page.getByTestId("service-user-detail-devices")).toContainText("Devices (1)", {
      timeout: 60_000,
    });
    await expect(page.getByTestId(`device-row-${name}`)).toContainText("uf CLI 0.4 · Linux");
  });

  test("pw-device-move-happy", async ({ page, request, auth }) => {
    // Mei moves the kitchen dashboard to another of her service users.
    const { email, codes } = await asOwner(request, auth, "devmove");
    const [from, to] = await seedServiceUsers(request, email, `mv${Date.now()}`, 2);
    const name = `kitchen-${Date.now()}`;
    await signInAs(page, request, codes, from.handle, name);

    await openDetail(page, from.id);
    const row = page.getByTestId(`device-row-${name}`);
    await expect(row).toBeVisible({ timeout: 30_000 });
    await row.getByTestId("device-move").getByRole("button").click();
    const dialog = page.getByTestId("device-dialog-move");
    await expect(dialog).toContainText(`${name} acts as @${from.handle} today.`);
    // The current service user isn't offered.
    await expect(page.getByTestId(`device-move-pick-${from.handle}`)).toHaveCount(0);
    await page.getByTestId(`device-move-pick-${to.handle}`).getByRole("radio").check();
    await expectNoA11yViolations(page, "move dialog");
    await page.getByTestId("device-dialog-move-submit").getByRole("button").click();
    await answerStepUp(page, await codes.next());

    await expect(page.getByTestId("service-user-detail-devices")).toContainText("Devices (0)", {
      timeout: 30_000,
    });
    await openDetail(page, to.id);
    await expect(page.getByTestId(`device-row-${name}`)).toBeVisible({ timeout: 30_000 });
  });

  test("pw-device-rename-and-sign-out-happy", async ({ page, request, auth }) => {
    const { email, codes } = await asOwner(request, auth, "devout");
    const [su] = await seedServiceUsers(request, email, `out${Date.now()}`, 1);
    const name = `runner-${Date.now()}`;
    const deviceCode = await signInAs(page, request, codes, su.handle, name);

    await openDetail(page, su.id);
    await page.getByTestId(`device-row-${name}`).getByTestId("device-rename").getByRole("button").click();
    const input = page.getByTestId("device-dialog-rename-name").locator("input");
    await expect(input).toHaveValue(name);
    await input.fill(`${name} (us-west-2)`);
    await page.getByTestId("device-dialog-rename-save").getByRole("button").click();
    const renamed = page.getByTestId(`device-row-${name} (us-west-2)`);
    await expect(renamed).toBeVisible({ timeout: 30_000 });

    await renamed.getByTestId("device-sign-out").getByRole("button").click();
    await expect(page.getByTestId("device-dialog-sign-out")).toContainText("Its token stops working straight away.");
    await expectNoA11yViolations(page, "sign out dialog");
    await page.getByTestId("device-dialog-sign-out-submit").getByRole("button").click();
    await expect(page.getByTestId("service-user-detail-devices-empty")).toContainText(
      `No devices are signed in as @${su.handle}.`,
      { timeout: 30_000 },
    );
    // A signed-out device can't collect a token any more.
    const after = await poll(request, deviceCode);
    expect(after.status).toBe(400);
  });

  test("pw-device-only-own-service-users-sad", async ({ page, request, auth }) => {
    const other = uniqueEmail("devother");
    await request.post("/api/test/seed-data", {
      data: { scenario: "auth_basic_user", email: other, password: PASSWORD },
    });
    await serviceUserLab(request, { action: "join_creators", email: other });
    const [theirs] = await seedServiceUsers(request, other, `theirs${Date.now()}`, 1);

    const { email } = await asOwner(request, auth, "devmine");
    const [mine] = await seedServiceUsers(request, email, `mine${Date.now()}`, 1);
    const { userCode } = await startDevice(request, `dev-${Date.now()}`);
    await openConfirm(page, userCode);
    await expect(page.getByTestId(`device-pick-${mine.handle}`)).toBeVisible();
    await expect(page.getByTestId(`device-pick-${theirs.handle}`)).toHaveCount(0);
    await expect(page.getByTestId("device-acts-as")).toContainText("Only service users you own are listed.");
  });

  test("pw-device-full-and-paused-switched-off-sad", async ({ page, request, auth }) => {
    const { email } = await asOwner(request, auth, "devfull");
    const stamp = Date.now();
    const [full, open] = await seedServiceUsers(request, email, `full${stamp}`, 2);
    const [paused] = await seedServiceUsers(request, email, `paused${stamp}`, 1, true);
    await serviceUserLab(request, { action: "seed_tokens", service_user_id: full.id, count: 10 });
    const { userCode } = await startDevice(request, `dev-${stamp}`);
    await openConfirm(page, userCode);

    const fullPick = page.getByTestId(`device-pick-${full.handle}`);
    await expect(fullPick).toHaveAttribute("aria-disabled", "true");
    await expect(fullPick.getByRole("radio")).toBeDisabled();
    await expect(fullPick).toContainText("(can't use now)");
    await expect(page.getByTestId(`device-pick-${paused.handle}`).getByRole("radio")).toBeDisabled();
    await expect(page.getByTestId(`device-pick-${open.handle}`).getByRole("radio")).toBeEnabled();
    const reasons = page.getByTestId("device-pick-reasons");
    await expect(reasons).toContainText(
      `@${full.handle}: it has 10 of 10 tokens; sign out a device or revoke a token first`,
    );
    await expect(reasons).toContainText(`@${paused.handle}: it's paused; resume it first`);
    await expectCleanLook(page, "switched-off service users");
  });

  test("pw-device-wrong-code-and-deny-sad", async ({ page, request, auth }) => {
    const { email } = await asOwner(request, auth, "devdeny");
    await seedServiceUsers(request, email, `deny${Date.now()}`, 1);
    await page.goto("/auth/device");
    await waitForAppReady(page);
    await page.getByTestId("device-code").locator("input").fill("WDJB-MJHI");
    await page.getByTestId("device-continue").getByRole("button").click();
    await expect(page.getByTestId("device-code-error")).toContainText(
      "That code doesn't match a sign-in request. Check it against your terminal.",
      { timeout: 30_000 },
    );

    const { deviceCode, userCode } = await startDevice(request, `dev-${Date.now()}`);
    await openConfirm(page, userCode);
    await page.getByTestId("device-deny").getByRole("button").click();
    await expect(page.getByTestId("device-denied")).toContainText("You denied the sign-in.", {
      timeout: 30_000,
    });
    const refused = await poll(request, deviceCode);
    expect(refused.body.error).toBe("access_denied");
  });

  test("pw-device-cant-create-sad", async ({ page, request, auth }) => {
    // Lucas has no service user and isn't a Service user creator.
    await auth.signIn({ email: uniqueEmail("devlucas"), password: PASSWORD, referer: "/user/account-settings" });
    const { userCode } = await startDevice(request, `dev-${Date.now()}`);
    await openConfirm(page, userCode);
    const empty = page.getByTestId("device-no-service-user");
    await expect(empty).toContainText("Devices sign in as one of your service users");
    await expect(empty.getByRole("link", { name: "Request access" })).toHaveCount(0);
    await expect(page.getByTestId("device-fact-code")).toHaveCount(0);
    await expect(page.getByTestId("device-allow").getByRole("button")).toBeDisabled();
    await expect(page.getByTestId("device-deny").getByRole("button")).toBeDisabled();
  });

  test("pw-device-request-creators-in-place-happy", async ({ page, request, auth }) => {
    // Lucas can't create a service user, so he asks for Service user creators from the
    // device page without leaving it.
    await auth.signIn({ email: uniqueEmail("devreq"), password: PASSWORD, referer: "/user/account-settings" });
    const { userCode } = await startDevice(request, `dev-${Date.now()}`);
    await openConfirm(page, userCode);
    const cta = page.getByTestId("device-request-access");
    await cta.getByRole("button", { name: "Request access" }).click();
    await expect(page.getByTestId("permission-request-fields")).toBeVisible();
    await expect(page.getByTestId("permission-request-target")).toContainText("Group");
    await expect(page.getByTestId("permission-request-target").locator("input")).toHaveValue(
      "Service user creators",
    );
    await expect(page.getByTestId("permission-request-for")).toHaveCount(0);

    // The reason is required: Gauge refuses a request without one.
    await page.getByTestId("permission-request-send").click();
    await expect(page.getByTestId("permission-request-error")).toContainText(
      "Add a reason so the owners can decide.",
    );
    await expect(page.getByTestId("permission-request-fields")).toBeVisible();

    await page
      .getByTestId("permission-request-reason")
      .locator("textarea")
      .fill("Signing in the uf CLI on my laptop");
    await page.getByTestId("permission-request-send").click();
    await expect(page.getByTestId("permission-request-fields")).toBeHidden();
    const sent = cta.getByTestId("permission-request-sent");
    await expect(sent).toContainText("Request sent");
    await expect(sent).toContainText("Sent just now");
    await expect(cta.getByRole("button", { name: "Request access" })).toHaveCount(0);
    await expect(page.getByTestId("device-allow").getByRole("button")).toBeDisabled();
  });

  test("pw-device-request-creators-twice-sad", async ({ page, request, auth }) => {
    // A second request while the first is pending stays in the dialog with a plain line.
    await auth.signIn({ email: uniqueEmail("devreq2"), password: PASSWORD, referer: "/user/account-settings" });
    const send = async () => {
      const { userCode } = await startDevice(request, `dev-${Date.now()}`);
      await openConfirm(page, userCode);
      await page
        .getByTestId("device-request-access")
        .getByRole("button", { name: "Request access" })
        .click();
      await page
        .getByTestId("permission-request-reason")
        .locator("textarea")
        .fill("Signing in the uf CLI");
      await page.getByTestId("permission-request-send").click();
    };
    await send();
    await expect(page.getByTestId("permission-request-sent")).toContainText("Request sent");

    await send();
    await expect(page.getByTestId("permission-request-error")).toContainText("You already asked");
    await expect(page.getByTestId("permission-request-fields")).toBeVisible();
    await expect(page.getByTestId("permission-request-sent")).toHaveCount(0);
  });

  test("pw-devices-settings-page-happy", async ({ page, request, auth }) => {
    const { email, codes } = await asOwner(request, auth, "devlist");
    const [su] = await seedServiceUsers(request, email, `list${Date.now()}`, 1);
    const stamp = Date.now();
    await signInAs(page, request, codes, su.handle, `cli-box-${stamp}`);
    await signInAs(page, request, codes, su.handle, `kitchen-${stamp}`);

    // Phone last: on a phone the navigation collapses, and that choice is remembered for
    // the looks after it.
    for (const look of ["desktop-light", "desktop-dark", "phone"] as const) {
      await page.setViewportSize(look === "phone" ? PHONE : DESKTOP);
      if (look === "desktop-dark") {
        await useDarkMode(page);
      }
      await page.goto("/user/devices");
      await waitForAppReady(page);
      const pageEl = page.getByTestId("signed-in-devices-page");
      await expect(pageEl).toContainText("They never get your own access.", { timeout: 60_000 });
      await expect(
        page.getByTestId(`signed-in-devices-row-kitchen-${stamp}`),
        `kitchen row (${look})`,
      ).toBeVisible({ timeout: 30_000 });
      if (look !== "phone") {
        // On a phone the navigation is collapsed and its links aren't rendered.
        await expect(page.getByTestId("nav-user-devices"), `Devices nav entry (${look})`).toHaveCount(1);
      }
      await expectCleanLook(page, `devices page (${look})`);
    }

    // Search looks at the device, the app and the handle.
    const search = page.getByTestId("signed-in-devices-search").locator("input");
    await search.fill("cli-box");
    await expect(page.getByTestId(`signed-in-devices-row-cli-box-${stamp}`)).toBeVisible();
    await expect(page.getByTestId(`signed-in-devices-row-kitchen-${stamp}`)).toHaveCount(0);
    await search.fill("nothing-matches-this");
    await expect(page.getByTestId("signed-in-devices-no-match")).toContainText("No devices match");

    // Sign out from the list.
    await search.fill("");
    await page.getByTestId(`signed-in-devices-sign-out-kitchen-${stamp}`).getByRole("button").click();
    await page.getByTestId("signed-in-devices-sign-out-submit").getByRole("button").click();
    await expect(page.getByTestId(`signed-in-devices-row-kitchen-${stamp}`)).toHaveCount(0, { timeout: 30_000 });
  });

  test("pw-devices-settings-empty-happy", async ({ page, auth }) => {
    await auth.signIn({ email: uniqueEmail("devempty"), password: PASSWORD, referer: "/user/devices" });
    await page.goto("/user/devices");
    await waitForAppReady(page);
    await expect(page.getByTestId("signed-in-devices-empty")).toContainText("No devices yet", {
      timeout: 60_000,
    });
    await page.setViewportSize(PHONE);
    await expectCleanLook(page, "devices empty (phone)");
  });

  // The device collects its token, acts as its service user, and gets a new one after Move.
  test("pw-device-token-collect-happy", async ({ page, request, auth }) => {
    const { email, codes } = await asOwner(request, auth, "devtoken");
    const [from, to] = await seedServiceUsers(request, email, `tok${Date.now()}`, 2);
    const name = `collect-${Date.now()}`;
    const deviceCode = await signInAs(page, request, codes, from.handle, name);
    const granted = await poll(request, deviceCode);
    expect(granted.status, JSON.stringify(granted.body)).toBe(200);
    const token = granted.body.access_token as string;
    expect(token).toMatch(/^lptk_/);
    expect(await bearerStatus(request, token)).toBe(200);

    await openDetail(page, from.id);
    await expect(page.getByTestId("service-user-detail-tokens")).toContainText(`Device · ${name}`);
    await page.getByTestId(`device-row-${name}`).getByTestId("device-move").getByRole("button").click();
    await page.getByTestId(`device-move-pick-${to.handle}`).getByRole("radio").check();
    await page.getByTestId("device-dialog-move-submit").getByRole("button").click();
    await answerStepUp(page, await codes.next());
    await expect(page.getByTestId("service-user-detail-devices")).toContainText("Devices (0)", {
      timeout: 30_000,
    });
    // The old token stops now; the device gets a new one for the other service user.
    expect(await bearerStatus(request, token)).toBe(401);
    const again = await poll(request, deviceCode);
    expect(again.status, JSON.stringify(again.body)).toBe(200);
    expect(await bearerStatus(request, again.body.access_token)).toBe(200);
  });
});
