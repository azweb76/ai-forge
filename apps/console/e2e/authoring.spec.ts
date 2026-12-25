import { expect, test } from "@playwright/test";
import { e2eState } from "./env";

test("a scoped skill draft can be refined and exported from an imported factory", async ({ page }) => {
  const skill = "workers/foreman/skills/migration-check";
  const patch = `diff --git a/${skill}/SKILL.md b/${skill}/SKILL.md
new file mode 100644
--- /dev/null
+++ b/${skill}/SKILL.md
@@ -0,0 +1,5 @@
+---
+name: migration-check
+description: Check migrations before delivery.
+---
+Check migration order and rollback steps.
`;
  let generated = 0;
  await page.route("**/factory-drafts", async (route) => {
    generated += 1;
    expect(route.request().postDataJSON()).toEqual({
      factory: "default",
      scope: skill,
      intent: generated === 1 ? "Draft the migration checklist" : "Include rollback steps",
      ...(generated === 2 ? { previousDraft: "draft-1" } : {}),
    });
    await route.fulfill({ json: {
      id: `draft-${generated}`, factory: "default", mode: "patch", valid: true, diagnostics: [],
      patch, stages: [], skills: [{ resource: skill, workers: ["foreman"] }],
    } });
  });

  await page.goto("/console/#/factories/default/skills");
  await page.getByLabel("Operator token").fill(e2eState().token);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByRole("button", { name: "Draft skill with AI" }).click();

  const dialog = page.getByRole("dialog", { name: "Draft skill with AI" });
  await dialog.getByRole("textbox", { name: "Skill name" }).fill("migration-check");
  await dialog.getByRole("combobox", { name: "Scope" }).selectOption("foreman");
  await dialog.getByRole("textbox", { name: "What should the factory do?" }).fill("Draft the migration checklist");
  await dialog.getByRole("button", { name: "Generate draft" }).click();
  await expect(dialog.getByRole("heading", { name: "Review changes" })).toBeVisible();
  await expect(dialog.getByText(skill, { exact: false }).first()).toContainText("foreman");
  await expect(dialog.getByRole("button", { name: "Apply draft" })).toHaveCount(0);
  await dialog.getByRole("textbox", { name: "Refinement" }).fill("Include rollback steps");
  await dialog.getByRole("button", { name: "Revise draft" }).click();

  const download = page.waitForEvent("download");
  await dialog.getByRole("button", { name: "Download patch" }).click();
  expect((await download).suggestedFilename()).toBe("default-draft.patch");
  expect(generated).toBe(2);
});
