/**
 * PersonPicker on `/dev/person-picker`: search, single and multi picks, excluded rows,
 * the empty box, the keyboard path, source captions with kind badges, a picker of caller
 * rows only that never searches, and caller groups loaded for the typed query. Every
 * scenario runs on a desktop in light mode, on a phone, and on a desktop in dark mode.
 *
 * The picker is Orbital's ChipSelector (Persona variant), so picks sit inside the input:
 * the Persona selector in single mode, an avatar chip with a remove button in multi mode.
 * Options are `role="option"` rows inside `role="group"` sections named by their header.
 * Rows, chips and the selected Persona carry `data-value` (the pick's key, such as
 * `user:<id>`), and rows that can't be picked carry `data-disabled="true"`. The
 * `role="status"` line at the top of the open list says why the list is short.
 */
import { test, expect, waitForAppReady } from "./fixtures";
import {
  PASSWORD,
  expectNoA11yViolations,
  serviceUserLab,
  seedServiceUsers,
  uniqueEmail,
  useDarkMode,
} from "./helpers/service-users";

type Page = import("@playwright/test").Page;
type Request = import("@playwright/test").APIRequestContext;
type Locator = import("@playwright/test").Locator;

const DESKTOP = { width: 1280, height: 720 };
const PHONE = { width: 390, height: 844 };
const LOOKS = ["desktop-light", "phone", "desktop-dark"] as const;
type Look = (typeof LOOKS)[number];

/** A lowercase word no other test's names share, so searches only find this test's rows. */
function uniqueWord(): string {
  const letters = "abcdefghijklmnopqrstuvwxyz";
  let word = "q";
  for (let i = 0; i < 7; i++) word += letters[Math.floor(Math.random() * letters.length)];
  return word;
}

function capitalized(word: string): string {
  return word[0].toUpperCase() + word.slice(1);
}

async function personPickerLab(request: Request, body: Record<string, unknown>) {
  const res = await request.post("/api/test/person-picker", { data: body });
  expect(res.ok(), await res.text()).toBeTruthy();
  return (await res.json()) as Record<string, string>;
}

/** Seed a person someone else can search for; returns their user id. */
async function seedPerson(request: Request, displayName: string): Promise<string> {
  const email = uniqueEmail("pp-person");
  await request.post("/api/test/seed-data", {
    data: { scenario: "auth_basic_user", email, password: PASSWORD },
  });
  const out = await personPickerLab(request, {
    action: "person",
    email,
    display_name: displayName,
  });
  return out.user_id;
}

/** Seed a team in the stand-in team source; returns its id. */
async function seedTeam(request: Request, name: string, members = 4): Promise<string> {
  const out = await personPickerLab(request, { action: "team", name, members });
  return out.id;
}

/** Sign in a fresh viewer in `look`, then open the demo page. Returns their email. */
async function openDemo(
  page: Page,
  auth: { signIn: (o: { email: string; password: string; referer?: string }) => Promise<void> },
  look: Look,
  query = "",
): Promise<string> {
  const email = uniqueEmail("pp-viewer");
  await page.setViewportSize(look === "phone" ? PHONE : DESKTOP);
  await auth.signIn({ email, password: PASSWORD, referer: "/user/account-settings" });
  if (look === "desktop-dark") {
    await useDarkMode(page);
  }
  await page.goto(`/dev/person-picker${query}`);
  await waitForAppReady(page);
  await expect(page.getByTestId("person-picker-demo")).toBeVisible({ timeout: 60_000 });
  return email;
}

function section(page: Page, id: string): Locator {
  return page.getByTestId(id);
}

function input(page: Page, id: string): Locator {
  return section(page, id).getByRole("combobox");
}

/** The open listbox that belongs to `id`'s input. */
async function listFor(page: Page, id: string): Promise<Locator> {
  await expect(input(page, id)).toHaveAttribute("aria-expanded", "true");
  const controls = await input(page, id).getAttribute("aria-controls");
  expect(controls, "combobox names its listbox").toBeTruthy();
  return page.locator(`[id="${controls}"]`);
}

async function search(page: Page, id: string, text: string): Promise<Locator> {
  // Open from the keyboard (ArrowDown), not with a pointer click, so an open list over
  // the box can't eat it; fill() doesn't send key events, so it doesn't open the list.
  const box = input(page, id);
  await box.focus();
  if ((await box.getAttribute("aria-expanded")) !== "true") {
    await box.press("ArrowDown");
  }
  await box.fill(text);
  return listFor(page, id);
}

function row(list: Locator, name: string): Locator {
  return list.getByRole("option").filter({ hasText: name });
}

/** A section of the open list, by its exact header. */
function group(list: Locator, header: string): Locator {
  return list.getByRole("group", { name: header, exact: true });
}

/** A kind badge (Person, Team, Service user) at the end of a row. */
function badge(scope: Locator): Locator {
  return scope.getByText(/^(Person|Team|Service user)$/);
}

/** The picks inside the input: avatar chips (multi) or the selected Persona (single). */
function chips(page: Page, id: string): Locator {
  return section(page, id).locator(".orbital-tag-picker-control [data-value]");
}

/** The status line at the top of the open list, beside its listbox. */
function status(list: Locator): Locator {
  return list.locator("xpath=..").getByRole("status");
}

for (const look of LOOKS) {
  test.describe(`pw-person-picker [${look}]`, () => {
    test(`pw-person-picker-search-happy [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      await seedPerson(request, `Noor ${capitalized(word)}`);
      await openDemo(page, auth, look);

      const list = await search(page, "pp-multi", word);
      const noor = row(list, `Noor ${capitalized(word)}`);
      await expect(noor).toBeVisible({ timeout: 30_000 });
      await expect(row(group(list, "People"), `Noor ${capitalized(word)}`)).toBeVisible();
      await expect(noor.locator(".orbital-persona")).toBeVisible();
      await expect(noor).not.toContainText("@");
      if (look === "phone") {
        const box = await noor.boundingBox();
        expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
        const listBox = await list.boundingBox();
        const inputBox = await input(page, "pp-multi").boundingBox();
        expect(listBox?.width ?? 0).toBeGreaterThanOrEqual((inputBox?.width ?? 0) - 1);
      }
      await expectNoA11yViolations(page, `person picker list open (${look})`);
    });

    test(`pw-person-picker-empty-box-sad [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      await seedPerson(request, `Noor ${capitalized(word)}`);
      await openDemo(page, auth, look);
      const searched: string[] = [];
      page.on("request", (req) => {
        if (/search_people/i.test(req.url())) {
          searched.push(new URLSearchParams(req.postData() ?? "").get("query") ?? "");
        }
      });

      const box = input(page, "pp-multi");
      await box.click();
      const list = await listFor(page, "pp-multi");
      await expect(list.getByRole("option")).toHaveCount(0);
      await expect(status(list)).toHaveText("Type 2 or more letters to search.");

      await box.fill(word.slice(0, 1));
      await expect(status(list)).toHaveText("Type 2 or more letters to search.");
      await expect(list.getByRole("option")).toHaveCount(0);

      // A full search in another picker outlasts the debounce, so by the time it answers
      // any search for the one letter would have gone out too. None did.
      const answered = page.waitForResponse((res) => /search_people/i.test(res.url()));
      await input(page, "pp-single").fill(word);
      await answered;
      expect(searched).toEqual([word]);
      await expect(list.getByRole("option")).toHaveCount(0);
    });

    test(`pw-person-picker-multi-happy [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      const Word = capitalized(word);
      await seedPerson(request, `Noor ${Word}`);
      await seedTeam(request, `${Word} crew`);
      const email = await openDemo(page, auth, look);
      await serviceUserLab(request, { action: "join_creators", email });
      await seedServiceUsers(request, email, word, 1);

      let list = await search(page, "pp-multi", word);
      await row(list, `Noor ${Word}`).click();
      list = await search(page, "pp-multi", word);
      await row(list, `${Word} crew`).click();
      list = await search(page, "pp-multi", word);
      const bot = group(list, "Service users").getByRole("option");
      await expect(bot).toContainText("Service user · owned by you", { timeout: 30_000 });
      await bot.click();

      // The picks are chips inside the input, each with its avatar.
      await expect(chips(page, "pp-multi")).toHaveCount(3);
      await expect(
        section(page, "pp-multi").locator(".orbital-tag-picker-control .orbital-avatar"),
      ).toHaveCount(3);
      // Scanned once the list has closed: a closing list fades its rows mid-transition.
      await expect(list).toBeHidden();
      await expectNoA11yViolations(page, `person picker chips (${look})`);
      await expect(page.getByTestId("pp-multi-value")).toContainText(`Noor ${Word} (user)`);
      await expect(page.getByTestId("pp-multi-value")).toContainText(`${Word} crew (team)`);
      await expect(page.getByTestId("pp-multi-value")).toContainText("(service_user)");

      await section(page, "pp-multi")
        .getByRole("button", { name: `Remove ${Word} crew` })
        .click();
      await expect(chips(page, "pp-multi")).toHaveCount(2);
      await expect(page.getByTestId("pp-multi-value")).not.toContainText("crew");
    });

    test(`pw-person-picker-team-by-id-happy [${look}]`, async ({ page, request, auth }) => {
      // The server matches a team on its id, which isn't in the row's title; the
      // list must still show it, with the id on its second line.
      const Word = capitalized(uniqueWord());
      const id = await seedTeam(request, `${Word} crew`);
      await openDemo(page, auth, look);

      const list = await search(page, "pp-multi", id);
      const team = row(list, `${Word} crew`);
      await expect(team).toBeVisible({ timeout: 30_000 });
      await expect(group(list, "Teams").locator(`[data-value="team:${id}"]`)).toBeVisible();
      await team.click();

      await expect(chips(page, "pp-multi")).toHaveCount(1);
      await expect(page.getByTestId("pp-multi-value")).toContainText(`${Word} crew (team)`);
    });

    test(`pw-person-picker-single-replaces-happy [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      const Word = capitalized(word);
      await seedPerson(request, `Noor ${Word}`);
      const riya = await seedPerson(request, `Riya ${Word}`);
      await openDemo(page, auth, look);
      // Picking must not remount the page: a mark on the demo survives both picks.
      await page.getByTestId("person-picker-demo").evaluate((el) => {
        (el as HTMLElement & { ppMark?: number }).ppMark = 1;
      });

      let list = await search(page, "pp-single", word);
      await row(list, `Noor ${Word}`).click();
      await expect(chips(page, "pp-single")).toHaveCount(1);
      list = await search(page, "pp-single", word);
      await row(list, `Riya ${Word}`).click();
      await expect(chips(page, "pp-single")).toHaveCount(1);
      // The Persona selector: the pick is a Persona inside the input, not a chip.
      const picked = chips(page, "pp-single");
      await expect(picked).toHaveAttribute("data-value", `user:${riya}`);
      await expect(picked.locator(".orbital-persona")).toContainText(`Riya ${Word}`);
      await expect(section(page, "pp-single").getByRole("button", { name: /^Remove/ })).toHaveCount(0);
      await expect(page.getByTestId("pp-single-value")).toHaveText(`Riya ${Word} (user)`);
      expect(
        await page
          .getByTestId("person-picker-demo")
          .evaluate((el) => (el as HTMLElement & { ppMark?: number }).ppMark),
      ).toBe(1);
    });

    test(`pw-person-picker-excluded-disabled-sad [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      const Word = capitalized(word);
      const member = await seedPerson(request, `Noor ${Word}`);
      await seedPerson(request, `Riya ${Word}`);
      await openDemo(page, auth, look, `?exclude=${member}`);

      const list = await search(page, "pp-multi", word);
      const noor = list.locator(`[data-value="user:${member}"]`);
      await expect(noor).toHaveAttribute("data-disabled", "true", { timeout: 30_000 });
      await expect(noor).toHaveAttribute("aria-disabled", "true");
      await expect(row(list, `Riya ${Word}`)).toHaveAttribute("aria-disabled", "false");
      await expect(row(list, `Riya ${Word}`)).not.toHaveAttribute("data-disabled", "true");
      await noor.click({ force: true });
      await expect(chips(page, "pp-multi")).toHaveCount(0);
      await expect(page.getByTestId("pp-multi-value")).toHaveText("Nothing picked");
    });

    test(`pw-person-picker-keyboard-happy [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      const Word = capitalized(word);
      await seedPerson(request, `Noor ${Word}`);
      await openDemo(page, auth, look);

      const box = input(page, "pp-multi");
      await box.focus();
      await page.keyboard.type(word);
      const list = await listFor(page, "pp-multi");
      await expect(row(list, `Noor ${Word}`)).toBeVisible({ timeout: 30_000 });
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("Enter");
      await expect(chips(page, "pp-multi")).toHaveCount(1);
      await expect(box).toHaveValue("");

      await page.keyboard.press("Escape");
      await expect(box).toHaveAttribute("aria-expanded", "false");

      await page.keyboard.press("Backspace");
      await expect(chips(page, "pp-multi")).toHaveCount(0);
      await expect(page.getByTestId("pp-multi-value")).toHaveText("Nothing picked");
    });

    test(`pw-person-picker-kinds-sad [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      const Word = capitalized(word);
      await seedPerson(request, `Noor ${Word}`);
      await seedTeam(request, `${Word} crew`);
      await openDemo(page, auth, look);

      const list = await search(page, "pp-teams", word);
      await expect(row(list, `${Word} crew`)).toBeVisible({ timeout: 30_000 });
      await expect(row(list, `Noor ${Word}`)).toHaveCount(0);
      await expect(group(list, "People")).toHaveCount(0);
    });

    test(`pw-person-picker-sources-happy [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      const Word = capitalized(word);
      await seedPerson(request, `Noor ${Word}`);
      await seedTeam(request, `${Word} crew`);
      await openDemo(page, auth, look);

      const list = await search(page, "pp-sources", word);
      await expect(row(list, `${Word} crew`)).toBeVisible({ timeout: 30_000 });
      await expect(row(group(list, "People · Lepton users"), `Noor ${Word}`)).toBeVisible();
      await expect(
        row(group(list, "Teams · Polaron teams you belong to"), `${Word} crew`),
      ).toBeVisible();
      await expect(badge(row(list, `Noor ${Word}`))).toHaveText("Person");
      await expect(badge(row(list, `${Word} crew`))).toHaveText("Team");
      // The caller's "From this event" group doesn't match, so it isn't listed.
      await expect(group(list, "From this event")).toHaveCount(0);
      await expectNoA11yViolations(page, `person picker sources open (${look})`);
    });

    test(`pw-person-picker-sources-empty-group-sad [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      await seedPerson(request, `Riya ${capitalized(word)}`);
      await openDemo(page, auth, look);

      const list = await search(page, "pp-sources", word);
      await expect(row(list, `Riya ${capitalized(word)}`)).toBeVisible({ timeout: 30_000 });
      const teams = group(list, "Teams · Polaron teams you belong to");
      await expect(teams).toContainText("No teams match.");
      await expect(teams.getByRole("option")).toHaveCount(0);
    });

    test(`pw-person-picker-extra-group-happy [${look}]`, async ({ page, auth }) => {
      await openDemo(page, auth, look);

      await input(page, "pp-sources").click();
      const list = await listFor(page, "pp-sources");
      const author = group(list, "From this event").getByRole("option");
      await expect(author).toContainText("Author");
      await expect(author).toContainText("trigger.task.author");
      await expect(badge(author)).toHaveCount(0);
      await author.click();
      await expect(chips(page, "pp-sources")).toHaveCount(1);
      await expect(page.getByTestId("pp-sources-value")).toHaveText("Author (extra)");
    });

    test(`pw-person-picker-no-kinds-no-search-sad [${look}]`, async ({ page, auth }) => {
      await openDemo(page, auth, look);
      const searched: string[] = [];
      page.on("request", (req) => {
        if (/search_people/i.test(req.url())) {
          searched.push(new URLSearchParams(req.postData() ?? "").get("query") ?? "");
        }
      });

      const list = await search(page, "pp-extra-only", "zz");
      await expect(group(list, "People · Lepton users")).toContainText("No people match.");
      await expect(list.getByRole("option")).toHaveCount(0);
      // A picker that searches no kind has its answer already: no "Searching…" line.
      await expect(list.locator("xpath=..")).not.toContainText("Searching");
      // A search in another picker outlasts the debounce, so a search for "zz" would
      // have gone out by the time it answers. None did.
      const word = uniqueWord();
      const answered = page.waitForResponse((res) => /search_people/i.test(res.url()));
      await input(page, "pp-single").fill(word);
      await answered;
      expect(searched).toEqual([word]);
      await expect(section(page, "pp-extra-only").getByTestId("person-picker-error")).toHaveCount(0);
    });

    test(`pw-person-picker-extra-group-caption-happy [${look}]`, async ({ page, auth }) => {
      await openDemo(page, auth, look);

      const list = await search(page, "pp-extra-only", "In");
      const ines = row(group(list, "People · Lepton users"), "Ines Moreau");
      await expect(badge(ines)).toHaveText("Person");
      await expect(section(page, "pp-extra-only").getByTestId("person-picker-error")).toHaveCount(0);
      // Checked while the list is open: a closing list fades its labels mid-transition.
      await expectNoA11yViolations(page, `person picker caller rows (${look})`);
      await ines.click();
      await expect(page.getByTestId("pp-extra-only-value")).toHaveText("Ines Moreau (extra)");
    });

    test(`pw-person-picker-query-groups-happy [${look}]`, async ({ page, auth }) => {
      await openDemo(page, auth, look);

      // The stand-in source returns fifty groups per query; typing reaches group 55.
      const list = await search(page, "pp-groups", "Group 55");
      const group55 = row(list, "Group 55");
      await expect(group55).toBeVisible();
      await expect(list.getByRole("option")).toHaveCount(1);
      await group55.click();
      await expect(chips(page, "pp-groups")).toHaveCount(1);
      await expect(page.getByTestId("pp-groups-value")).toHaveText("Group 55 (extra)");
    });

    test(`pw-person-picker-query-groups-sad [${look}]`, async ({ page, auth }) => {
      await openDemo(page, auth, look);

      const list = await search(page, "pp-groups", "zzz");
      await expect(list).not.toContainText("Permission groups");
      await expect(list.getByRole("option")).toHaveCount(0);
      await expect(chips(page, "pp-groups")).toHaveCount(0);
    });

    test(`pw-person-picker-defaults-unchanged-happy [${look}]`, async ({ page, request, auth }) => {
      const word = uniqueWord();
      const Word = capitalized(word);
      await seedPerson(request, `Noor ${Word}`);
      await seedTeam(request, `${Word} crew`);
      await openDemo(page, auth, look);

      const list = await search(page, "pp-multi", word);
      await expect(row(list, `${Word} crew`)).toBeVisible({ timeout: 30_000 });
      await expect(row(group(list, "People"), `Noor ${Word}`)).toBeVisible();
      await expect(list).not.toContainText("Lepton users");
      await expect(list).not.toContainText("Polaron teams you belong to");
      await expect(list).not.toContainText("No teams match.");
      await expect(badge(list)).toHaveCount(0);
    });
  });
}
