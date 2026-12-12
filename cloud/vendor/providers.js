// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
// 每个连接指向一份专用的正文或全书大纲。只处理纯文本/Markdown，拒绝有损的结构转换。
import { tencentId, tencentResult } from './tencent.js';
import { endpoints } from './oauth.js';

export function resolveDocumentId(provider, value) {
    if (provider === 'tencent') return tencentId(value);
    if (typeof value !== 'string' || !value.startsWith('https://')) return checkDocumentId(value);
    let url;
    try { url = new URL(value); } catch { throw new Error('无法识别文档链接'); }
    if (url.username || url.password || url.port) throw new Error('请提供官方文档链接');
    if (provider === 'google' && url.hostname === 'docs.google.com') {
        const id = /^\/document\/(?:u\/\d+\/)?d\/([a-zA-Z0-9_-]+)(?:\/|$)/.exec(url.pathname)?.[1];
        if (id && id !== 'e') return checkDocumentId(id);
    }
    if (provider === 'notion' && /(^|\.)notion\.(so|site)$/.test(url.hostname)) {
        const page = url.searchParams.get('p') || url.pathname.split('/').filter(Boolean).at(-1) || '';
        const id = /(?:^|-)([a-f0-9]{8}-?[a-f0-9]{4}-?[a-f0-9]{4}-?[a-f0-9]{4}-?[a-f0-9]{12})$/i.exec(page)?.[1];
        if (id) return id.replaceAll('-', '');
    }
    throw new Error('请粘贴对应平台的文档编辑链接或文档 ID');
}

// Google 的 read_doc 有时只提供摘要结构。仅当使用官方服务时才向同一账号的 Docs API
// 取完整标签页和修订号，写入仍只使用 MCP update_doc。
async function googleDocument(server, id, result) {
    let doc = result.content ?? result;
    if (server.url?.href === endpoints.google.resource && (!doc.body?.content || !doc.revisionId || !doc.tabs?.length)) {
        const token = server.accessToken ? await server.accessToken() : server.tokenEnv ? process.env[server.tokenEnv] : server.token;
        let res;
        try {
            res = await fetch('https://docs.googleapis.com/v1/documents/' + id + '?includeTabsContent=true', {
                headers: { authorization: 'Bearer ' + token }, signal: AbortSignal.timeout(15000), redirect: 'error',
            });
            if (res.ok) {
                const reader = res.body.getReader();
                const chunks = [];
                let bytes = 0;
                for (;;) {
                    const { value, done } = await reader.read();
                    if (done) break;
                    bytes += value.length;
                    if (bytes > 4194304) { await reader.cancel(); throw new Error(); }
                    chunks.push(value);
                }
                doc = JSON.parse(Buffer.concat(chunks).toString('utf8'));
            }
        } catch { throw new Error('Google 文档完整结构读取失败或超过 4 MiB，请检查网络或拆分文档'); }
        if (!res.ok) throw new Error(`Google Docs API 无法读取文档（HTTP ${res.status}），请检查 API 启用状态和文档权限`);
        if (!doc?.tabs?.length || doc.documentId !== id) throw new Error('Google 文档结构不完整');
    }
    if (doc.tabs?.length) {
        if (doc.tabs.length !== 1 || doc.tabs[0].childTabs?.length) throw new Error('请使用单标签的 Google 纯文本文档');
        doc = { ...doc, body: doc.tabs[0].documentTab?.body ?? doc.body };
    }
    return googleText(doc, id);
}

export function notionTools(server, names, definitions) {
    const read = server.tools.read ?? ['notion-fetch', 'fetch'].find(name => names.has(name));
    const write = server.tools.write ?? ['notion-update-page', 'update-page', 'notion_update_page', 'update_page'].find(name => names.has(name));
    const schema = definitions?.get(write);
    return { ...server, tools: { read, write }, wrapped: !!schema?.properties?.data && !schema.properties.page_id };
}

export function checkDocumentId(id) {
    if (typeof id !== 'string' || !/^[A-Za-z0-9_-]{1,200}$/.test(id)) {
        throw new Error('请输入文档 ID（字母、数字、横线或下划线），不要填分享链接或密钥');
    }
    return id;
}

function googleText(doc, id) {
    const body = doc?.body?.content;
    if (!Array.isArray(body) || !body.length || (doc.documentId && doc.documentId !== id) || doc.tabs?.length > 1) {
        throw new Error('请使用单标签的 Google 纯文本文档');
    }
    let text = '';
    for (const block of body) {
        if (block.sectionBreak && !text) continue;
        if (!Array.isArray(block.paragraph?.elements) || block.paragraph.bullet) throw new Error('Google 文档包含表格、列表或非文本结构');
        for (const el of block.paragraph.elements) {
            if (typeof el.textRun?.content !== 'string' || el.textRun.suggestedInsertionIds?.length || el.textRun.suggestedDeletionIds?.length) {
                throw new Error('Google 文档有非文本内容或待处理建议');
            }
            text += el.textRun.content;
        }
    }
    if (!text.endsWith('\n') || body.at(-1).endIndex !== text.length + 1) throw new Error('Google 文档范围不完整');
    return { text: text.slice(0, -1), revision: doc.revisionId };
}

function notionText(result) {
    const raw = typeof result === 'string' ? result : result.text ?? result.markdown;
    if (typeof raw !== 'string') throw new Error('Notion 没有返回页面正文');
    if (/<(?:truncated|unknown-block)\b/i.test(raw) || (raw.match(/<content>/g) ?? []).length > 1) throw new Error('Notion 页面被截断或包含多个内容区域');
    if (/<blank-page\s*\/>/.test(raw) && !raw.includes('<content>')) return { text: '' };
    const match = /<content>\n?([\s\S]*?)\n?<\/content>/.exec(raw);
    if (!match && result.markdown === undefined) throw new Error('未找到完整的 Notion 页面正文');
    const text = match ? match[1] : raw;
    if (/<\/?(?:page|database|image|file|video|audio|pdf|synced_block|unknown|unsupported|table|content)\b/i.test(text)) {
        throw new Error('请使用不含子页面、嵌入对象或表格的独立 Notion 文本页');
    }
    return { text: text === '<empty-block/>' ? '' : text };
}

export function documentToolNames({ provider, tools }) {
    const readName = tools.read ?? { google: 'read_doc', notion: 'notion-fetch', tencent: 'get_content', mcp: 'read_document' }[provider];
    const writeName = tools.write ?? { google: 'update_doc', notion: 'notion-update-page', tencent: 'create_smartcanvas_by_markdown', mcp: 'write_document' }[provider];
    return { readName, writeName };
}

export function documentAdapter(server, call, id) {
    checkDocumentId(id);
    const { provider } = server;
    const { readName, writeName } = documentToolNames(server);
    return {
        async read() {
            const raw = await call(readName, provider === 'google' ? { documentId: id } : provider === 'tencent' ? { file_id: id } : { id });
            if (provider === 'tencent') {
                const result = tencentResult(raw);
                const text = result?.content ?? result?.text;
                if (typeof text !== 'string') throw new Error('腾讯文档未返回完整正文，请核对文件 ID 和权限');
                return { text };
            }
            if (raw?.truncated || raw?.has_more || raw?.error || raw?.success === false) throw new Error('云文档返回错误或内容被截断，已停止同步');
            if (provider === 'google') return googleDocument(server, id, raw);
            if (provider === 'notion') return notionText(raw);
            if (typeof raw.text !== 'string' || typeof raw.version !== 'string' || !raw.version) {
                throw new Error('通用文档 MCP 需要返回 text 和 version');
            }
            return { text: raw.text, revision: raw.version };
        },
        async write(before, text, title, folderId) {
            if (provider === 'google') {
                if (typeof before.revision !== 'string' || !before.revision) throw new Error('缺少 Google 修订号，无法安全写入');
                const requests = [];
                // Docs 索引按 UTF-16 计算，保留最后一个强制换行。
                if (before.text) requests.push({ deleteContentRange: { range: { startIndex: 1, endIndex: before.text.length + 1 } } });
                requests.push({ insertText: { location: { index: 1 }, text } });
                await call(writeName, { documentId: id, requests, writeControl: { requiredRevisionId: before.revision } });
            } else if (provider === 'notion') {
                // 精确匹配旧正文。空页只插入，不清空可能已被他人填写的页面。
                const update = before.text
                    ? { page_id: id, command: 'update_content', content_updates: [{ old_str: before.text, new_str: text }] }
                    : { page_id: id, command: 'insert_content', position: { type: 'end' }, content: text };
                await call(writeName, server.wrapped ? { data: update } : update);
            } else if (provider === 'tencent') {
                // get_content + Markdown 新建，避免把「追加」误当成「替换」。
                const field = writeName === 'create_smartcanvas_by_mdx' ? 'mdx' : 'markdown';
                const copy = tencentResult(await call(writeName, { title, [field]: text, ...(folderId ? { parent_id: folderId } : {}) }));
                const copyId = copy?.file_id;
                if (!copyId || copyId === id) throw new Error('未获得新文档 ID，请检查云端是否已创建副本，勿重复推送');
                return checkDocumentId(copyId);
            } else {
                await call(writeName, { id, text, expectedVersion: before.revision });
            }
            return id;
        },
    };
}
