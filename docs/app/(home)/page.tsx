import type { Metadata } from "next";
import HomePageContent from "@/components/home-page";
import { homeImageRoute } from "@/lib/shared";

export const metadata: Metadata = {
  title: "Lokey — A firmware framework for input devices",
  description: "A firmware framework for input devices",
  openGraph: {
    images: homeImageRoute,
  },
};

export default function Page() {
  return <HomePageContent />;
}
