import { lazy, type ComponentProps, type ComponentType, type LazyExoticComponent } from "react";
import { PartNotLoaded } from "../components/PartNotLoaded";
import { isDynamicImportError } from "./vitePreloadRecovery";

type AnyComponent = Parameters<typeof lazy>[0] extends () => Promise<{ default: infer Component }>
  ? Component
  : never;

/**
 * A part of the page whose code loads when it is first shown. If that fails, another component
 * stands in for this part alone, so that the rest of the page stays with what is written in it.
 */
export function lazyPart<Part extends AnyComponent>(
  load: () => Promise<{ default: Part }>,
  NotLoaded: ComponentType<ComponentProps<Part>> = PartNotLoaded,
): LazyExoticComponent<Part> {
  return lazy(async () => {
    try {
      return await load();
    } catch (error) {
      if (!isDynamicImportError(error)) throw error;
      // It is only ever rendered, with the props of this part.
      return { default: NotLoaded as Part };
    }
  });
}
