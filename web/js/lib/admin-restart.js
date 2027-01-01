// @ts-check
// After "Run with administrator rights": whether Candela came back with them. The
// page that asked keeps which run asked (`instance` of /api/status) and when; the
// first status of another run answers it.

/** How long after asking a new run still counts as the restart that was asked for. */
export const ADMIN_RESTART_WAIT = 5 * 60_000;

/**
 * What a status says about a restart asked for at `asked`.
 * @param {{run: string, at: number} | null} asked
 * @param {any} status  /api/status
 * @param {number} now
 * @returns {'none' | 'waiting' | 'with' | 'without'}  `none`: nothing (or nothing current) was asked.
 */
export function adminRestart(asked, status, now) {
  if (!asked || typeof asked.run !== 'string' || !Number.isFinite(asked.at) || now - asked.at > ADMIN_RESTART_WAIT) return 'none';
  const run = String(status?.instance ?? '');
  if (!run || run === asked.run) return 'waiting';
  return status?.admin === true ? 'with' : 'without';
}
