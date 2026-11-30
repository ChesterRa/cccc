import { useLayoutEffect, useState } from "react";

/** Keep the last visible dock height while reading mode or the keyboard hides it. */
export function useRuntimeDockHeight(element: HTMLElement | null, groupId: string): number {
  const [measurement, setMeasurement] = useState<{
    element: HTMLElement;
    groupId: string;
    height: number;
  } | null>(null);

  useLayoutEffect(() => {
    if (!element) return;
    const measure = () => {
      const height = Math.ceil(element.getBoundingClientRect().height);
      if (!height) return;
      setMeasurement((current) =>
        current?.element === element && current.groupId === groupId && current.height === height
          ? current
          : { element, groupId, height },
      );
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element, { box: "border-box" });
    return () => observer.disconnect();
  }, [element, groupId]);

  return measurement?.element === element && measurement.groupId === groupId
    ? measurement.height
    : 0;
}
