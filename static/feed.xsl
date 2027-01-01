<?xml version="1.0" encoding="utf-8"?>
<!-- Stylesheet for the theme's RSS 2.0 and Atom 1.0 feeds.
     Browsers apply it when a reader opens /rss.xml or /atom.xml directly, so
     they see a readable page instead of raw XML. Feed readers ignore it.
     One stylesheet handles both formats; the copy decides by the root element.
     The interface language follows the feed's own xml:lang (Atom) or
     <language> (RSS), so no site configuration is needed here. No external
     resources: fonts are system stacks, colours follow prefers-color-scheme. -->
<xsl:stylesheet version="1.0"
                xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
                xmlns:atom="http://www.w3.org/2005/Atom"
                exclude-result-prefixes="atom">
  <xsl:output method="html" encoding="utf-8" indent="yes"
              doctype-system="about:legacy-compat"/>
  <xsl:strip-space elements="*"/>

  <xsl:variable name="lang">
    <xsl:choose>
      <xsl:when test="/feed/@xml:lang"><xsl:value-of select="/feed/@xml:lang"/></xsl:when>
      <xsl:when test="/rss/channel/language"><xsl:value-of select="/rss/channel/language"/></xsl:when>
      <xsl:otherwise>en</xsl:otherwise>
    </xsl:choose>
  </xsl:variable>
  <xsl:variable name="zh" select="starts-with($lang, 'zh')"/>
  <xsl:variable name="self">
    <xsl:choose>
      <xsl:when test="/feed/link[@rel='self']/@href"><xsl:value-of select="/feed/link[@rel='self']/@href"/></xsl:when>
      <xsl:when test="/rss/channel/atom:link[@rel='self']/@href"><xsl:value-of select="/rss/channel/atom:link[@rel='self']/@href"/></xsl:when>
      <xsl:otherwise/>
    </xsl:choose>
  </xsl:variable>

  <xsl:template match="/feed | /rss">
    <html lang="{$lang}">
      <head>
        <meta charset="utf-8"/>
        <meta name="viewport" content="width=device-width, initial-scale=1"/>
        <meta name="robots" content="noindex"/>
        <title>
          <xsl:choose>
            <xsl:when test="$zh">订阅源：<xsl:value-of select="/feed/title | /rss/channel/title"/></xsl:when>
            <xsl:otherwise>Feed: <xsl:value-of select="/feed/title | /rss/channel/title"/></xsl:otherwise>
          </xsl:choose>
        </title>
        <style>
html{color-scheme:light dark;background:#fff;color:#3c3c43;font:16px/1.6 -apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC","Hiragino Sans GB","Microsoft YaHei","Noto Sans CJK SC",sans-serif}
body{max-width:44rem;margin:0 auto;padding:2rem 1.25rem 4rem}
h1{font-size:1.5rem;line-height:1.3;margin:0 0 .5rem}
h2{font-size:1.1rem;margin:2.5rem 0 1rem}
p{margin:.5rem 0}
.lede{color:#6b6b74}
.code{display:block;word-break:break-all;padding:.75rem 1rem;border:1px solid #e2e2e8;border-radius:.5rem;background:#f6f6f7;font:14px/1.5 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;margin:.75rem 0 1.25rem}
ol{padding-left:1.5rem;margin:0}
li{margin:.9rem 0}
li a{font-weight:600}
.meta{display:block;font-size:.875rem;color:#6b6b74;margin-left:.25rem}
@media (prefers-color-scheme:dark){html{background:#161618;color:#e6edf3}.lede,.meta{color:#9da5b4}.code{background:#1b1b1f;border-color:#2c2c33}}
        </style>
      </head>
      <body>
        <h1>
          <xsl:value-of select="/feed/title | /rss/channel/title"/>
        </h1>
        <p class="lede">
          <xsl:value-of select="/feed/subtitle | /rss/channel/description"/>
        </p>
        <p>
          <xsl:choose>
            <xsl:when test="$zh">这是一个 Web 订阅源（<xsl:choose><xsl:when test="/feed">Atom</xsl:when><xsl:otherwise>RSS</xsl:otherwise></xsl:choose>）。把下面的地址复制到阅读器，即可在新内容发布时自动获取。</xsl:when>
            <xsl:otherwise>This is a web feed (<xsl:choose><xsl:when test="/feed">Atom</xsl:when><xsl:otherwise>RSS</xsl:otherwise></xsl:choose>). Copy the address below into your feed reader to receive new content automatically.</xsl:otherwise>
          </xsl:choose>
        </p>
        <xsl:if test="$self">
          <code class="code"><xsl:value-of select="$self"/></code>
        </xsl:if>
        <h2>
          <xsl:choose>
            <xsl:when test="$zh">最新条目</xsl:when>
            <xsl:otherwise>Recent entries</xsl:otherwise>
          </xsl:choose>
        </h2>
        <ol>
          <xsl:apply-templates select="/feed/entry | /rss/channel/item"/>
        </ol>
      </body>
    </html>
  </xsl:template>

  <xsl:template match="entry | item">
    <li>
      <a>
        <xsl:attribute name="href">
          <xsl:choose>
            <xsl:when test="self::entry"><xsl:value-of select="link[@rel='alternate' or not(@rel)]/@href"/></xsl:when>
            <xsl:otherwise><xsl:value-of select="link"/></xsl:otherwise>
          </xsl:choose>
        </xsl:attribute>
        <xsl:value-of select="title"/>
      </a>
      <xsl:if test="updated | pubDate">
        <span class="meta">
          <xsl:choose>
            <xsl:when test="self::entry"><xsl:value-of select="updated"/></xsl:when>
            <xsl:otherwise><xsl:value-of select="pubDate"/></xsl:otherwise>
          </xsl:choose>
        </span>
      </xsl:if>
    </li>
  </xsl:template>
</xsl:stylesheet>
