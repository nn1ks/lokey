import { getPageImageUrl, source } from "@/lib/source";
import { notFound } from "next/navigation";
import { ImageResponse } from "takumi-js/response";
import { appName } from "@/lib/shared";
import DocsTemplate from "@/components/takumi/image/docs";
import fs from "node:fs";
import path from "node:path";

export const revalidate = false;

const logo = fs.readFileSync(
  path.join(process.cwd(), "public/logo-white.svg"),
  "utf8",
);
const logoDataUri = `data:image/svg+xml;base64,${Buffer.from(logo).toString("base64")}`;

export async function GET(
  _req: Request,
  { params }: RouteContext<"/og/docs/[...slug]">,
) {
  const { slug } = await params;
  const page = source.getPage(slug.slice(0, -1));
  if (!page) notFound();

  return new ImageResponse(
    <DocsTemplate
      title={page.data.title}
      description={page.data.description}
      icon={<img src={logoDataUri} width={56} height={56} alt="" />}
      primaryColor="hsl(48, 30%, 47%)"
      primaryTextColor="hsl(48, 50%, 60%)"
      site={appName}
      typeLabel="Documentation"
    />,
    { width: 1200, height: 630, format: "webp" },
  );
}

export function generateStaticParams() {
  return source.getPages().map((page) => ({
    lang: page.locale,
    slug: getPageImageUrl(page).segments,
  }));
}
