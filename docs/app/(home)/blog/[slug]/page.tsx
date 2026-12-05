import { notFound } from "next/navigation";
import { blogAuthors, blogSource, getBlogPageImageUrl } from "@/lib/source";
import { findPost, getPosts } from "@/lib/blog";
import { getMDXComponents } from "@/components/mdx";
import {
  BlogAuthors,
  BlogBackLink,
  BlogBody,
  BlogDate,
  BlogDescription,
  BlogHeader,
  BlogPage,
  BlogPostNav,
  BlogTags,
  BlogTitle,
} from "@/components/blog";
import { Metadata } from "next";

export default async function Page(props: PageProps<"/blog/[slug]">) {
  const { slug } = await props.params;
  const page = blogSource.getPage([slug]);
  const found =
    page && findPost(getPosts(blogSource.getPages(), blogAuthors), page.url);
  if (!page || !found) notFound();

  const { post, newer, older } = found;
  const MDX = page.data.body;

  return (
    <BlogPage toc={page.data.toc}>
      <BlogHeader>
        <BlogBackLink href="/blog" />
        <BlogTitle>{post.title}</BlogTitle>
        <BlogDescription>{post.description}</BlogDescription>
        <div className="w-full flex justify-between items-center">
          <BlogAuthors authors={post.authors} />
          {post.date && (
            <BlogDate date={post.date} className="text-fd-muted-foreground" />
          )}
        </div>
        <BlogTags tags={post.tags} />
      </BlogHeader>
      <BlogBody>
        <MDX components={getMDXComponents()} />
      </BlogBody>
      <BlogPostNav newer={newer} older={older} />
    </BlogPage>
  );
}

export function generateStaticParams(): { slug: string }[] {
  if (blogSource.getPages().length === 0) {
    return [{ slug: "__no_posts__" }];
  }
  return blogSource.getPages().map((page) => ({
    slug: page.slugs[0],
  }));
}

export async function generateMetadata(
  props: PageProps<"/blog/[slug]">,
): Promise<Metadata> {
  const params = await props.params;
  const page = blogSource.getPage([params.slug]);
  if (!page) notFound();

  return {
    title: `${page.data.title} | Lokey`,
    description: page.data.description,
    openGraph: {
      images: getBlogPageImageUrl(page).url,
    },
  };
}
