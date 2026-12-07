import ProgressClient from "./progress-client";

// RouteGuard drops this segment until auth resolves, so opt out of instant-navigation validation.
export const instant = false;

export default function ProgressPage() {
  return <ProgressClient />;
}
