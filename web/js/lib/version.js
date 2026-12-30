// @ts-check
// When the service changes under an open page (an update restarted it), the page
// loads itself again, so old code never runs against a new service (no DOM).

/**
 * What a page loaded with service version `loaded` does when the service reports
 * `now`: nothing for the same version; 'reload' when no editor holds unsaved work;
 * otherwise 'ask', once per version (`stayed`: the version the user chose to keep
 * working on for now; the page reloads once the work is saved).
 * @param {string | null} loaded
 * @param {string | null | undefined} now
 * @param {{ unsaved: boolean, stayed?: string | null }} state
 * @returns {'none' | 'reload' | 'ask'}
 */
export function versionStep(loaded, now, { unsaved, stayed = null }) {
  if (!loaded || typeof now !== 'string' || !now || now === loaded) return 'none';
  if (!unsaved) return 'reload';
  return now === stayed ? 'none' : 'ask';
}
