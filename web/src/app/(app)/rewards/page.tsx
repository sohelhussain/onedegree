import { redirect } from "next/navigation";

// RouteGuard drops this segment until auth resolves, so opt out of instant-navigation validation.
export const instant = false;

export default function RewardsRedirectPage() {
  redirect("/today");
}
