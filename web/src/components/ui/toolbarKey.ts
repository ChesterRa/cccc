import { buttonVariants } from "./button-variants";

// Keys in the compact toolbar above a preview (workspace files, attachments): 32px on
// desktop, 44px on phones. Neither key takes a size that also sets a minimum height,
// because the larger of the two heights would win over the one set here.
export const toolbarIconKey = `toolbar-icon-key ${buttonVariants({ variant: "ghost", size: "iconSm" })} max-sm:h-11 max-sm:w-11 max-sm:pointer-coarse:h-[44px] max-sm:pointer-coarse:w-[44px]`;

export const toolbarTextKey = `${buttonVariants({ variant: "ghost", size: null })} h-8 px-2 text-xs max-sm:h-11 max-sm:pointer-coarse:h-[44px]`;

// Keys in the title bar of the preview dialog: 40px on desktop, 44px on phones, with 18px icons.
export const dialogIconKey = `${buttonVariants({ variant: "ghost", size: "icon" })} max-sm:h-11 max-sm:w-11 max-sm:pointer-coarse:h-[44px] max-sm:pointer-coarse:w-[44px]`;

// Framed keys in chrome rows (pane title bars, the call bar, the member bar) keep a 32px frame
// on touch screens, as member tiles do. The 44px minimum that index.css gives every button
// would otherwise stretch the frame; an invisible pad keeps the touch area at 44px instead.
// That minimum is outside Tailwind's layers, so only the index.css classes named here can
// lower it. The pad is placed from the padding box, inside the 1px LCD frame, so 7px reaches
// 6px beyond the frame on each side. Neighbouring frames need 12px between them
// (framedTouchKeyGap), where their pads meet without overlapping.
export const framedTouchIconKey =
  "touch-frame-key relative pointer-coarse:h-8 pointer-coarse:w-8 pointer-coarse:before:absolute pointer-coarse:before:-inset-[7px] pointer-coarse:before:content-['']";
// A framed text key keeps the 44px minimum width and pads only above and below.
export const framedTouchTextKey =
  "touch-frame-text-key relative pointer-coarse:h-8 pointer-coarse:before:absolute pointer-coarse:before:inset-x-0 pointer-coarse:before:-inset-y-[7px] pointer-coarse:before:content-['']";
export const framedTouchKeyGap = "pointer-coarse:gap-3";
