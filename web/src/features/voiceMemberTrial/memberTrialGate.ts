/**
 * The member voice trial is offered only on a page opened with `?voice_member_trial=1`.
 * The parameter only shows the start action on this page; it is not saved, and a call
 * still needs an explicit click and the existing voice permission.
 */
export const MEMBER_TRIAL_PARAM = "voice_member_trial";

export function isMemberTrialPage(search: string = window.location.search): boolean {
  return new URLSearchParams(search).get(MEMBER_TRIAL_PARAM) === "1";
}

/** The trial needs the page parameter, voice in this Web, and a confirmed administrator. */
export function memberTrialAllowed(args: {
  page: boolean;
  voiceAllowed: boolean;
  webModeKnown: boolean;
  isWebAdmin: boolean | null | undefined;
}): boolean {
  return args.page && args.voiceAllowed && args.webModeKnown && args.isWebAdmin === true;
}
