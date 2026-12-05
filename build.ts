#!/usr/bin/env bun
/**
 * 演示站点的构建流程：Zola → feed.rss 别名 → Pagefind 索引。
 * 使用前请确保 `zola` 在 PATH 中。
 */
import { $ } from "bun";
import fs from "node:fs";

await $`zola build`;

// Zola 只加载扩展名为 .xml 的 feed 模板，而站点沿用历史的 /feed.rss 地址。
if (fs.existsSync("public/feed.xml")) {
  fs.copyFileSync("public/feed.xml", "public/feed.rss");
}

if (fs.existsSync("pagefind.yml")) {
  await $`bun x pagefind --site public`;
}
