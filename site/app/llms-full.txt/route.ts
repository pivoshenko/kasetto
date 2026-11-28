import { getOrderedDocsPages, getPageMarkdown } from "@/lib/markdown";

export const revalidate = false;

export async function GET() {
  const pages = await Promise.all(getOrderedDocsPages().map(getPageMarkdown));
  const body = pages.join("\n\n---\n\n");

  return new Response(body, {
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
}
