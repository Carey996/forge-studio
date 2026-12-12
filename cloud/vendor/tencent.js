// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
// 腾讯文档团队的 MCP 指南和新版 SkillHub 接口并存。只使用已知工具，不把服务返回的链接当请求地址。
export const TENCENT_ENDPOINT = 'https://docs.qq.com/openapi/mcp';
export const TENCENT_AUTH = 'https://docs.qq.com/scenario/open-claw.html?nlc=1';
const mdx = 'create_smartcanvas_by_mdx';
const markdown = 'create_smartcanvas_by_markdown';
const isId = value => typeof value === 'string' && /^[A-Za-z0-9_-]{1,200}$/.test(value);

export function tencentId(value) {
    if (isId(value)) return value;
    if (typeof value === 'string' && /^https:\/\/docs\.qq\.com\//i.test(value)) {
        const path = value.split(/[?#]/, 1)[0];
        const match = /^https:\/\/docs\.qq\.com\/(?:doc|smartcanvas)\/([A-Za-z0-9_-]{1,200})\/?$/i.exec(path);
        if (match) return match[1];
    }
    throw new Error('请粘贴腾讯文档的完整 docs.qq.com/doc/… 链接或文件 ID，也可按标题搜索');
}

export function tencentError(error) {
    const value = typeof error === 'object' && error ? [error.code, error.message, error.error, error.err_msg].join(' ') : String(error);
    const code = /\b(400006|400007|400008|400012|400016)\b/.exec(value)?.[1];
    return ({
        400006: '腾讯文档授权无效或已过期（400006），请在叙炉云文档中更新个人 Token',
        400007: '腾讯文档账号缺少当前操作所需的 VIP 权限（400007）',
        400008: '腾讯文档账号积分不足（400008）',
        400012: '腾讯文档授权已过期（400012），请在叙炉云文档中重新授权',
        400016: '腾讯文档类型不匹配（400016），请检查是否为智能文档',
    })[code];
}

export function tencentResult(result) {
    const data = result?.data ?? result;
    for (const part of [result, data]) {
        if (part?.error || part?.err_msg || part?.success === false || (part?.code != null && Number(part.code) !== 0 && Number(part.code) !== 200)) {
            throw new Error(tencentError(part) || '腾讯文档操作失败，请检查文件 ID 和访问权限');
        }
        if (part?.truncated || part?.has_more || part?.next_token || part?.is_over === false) throw new Error('腾讯文档返回内容不完整，已停止同步');
    }
    return data;
}

export function tencentCapabilities(names, tools) {
    const create = tools.write ?? (names.has(mdx) ? mdx : markdown);
    return {
        create: names.has(create) ? create : null,
        edit: ['smartcanvas.get_top_level_pages', 'smartcanvas.find', 'smartcanvas.edit'].every(name => names.has(name)),
        folder: names.has('manage.folder_list') && names.has('manage.query_folder_meta'),
    };
}

// 只更新单页中唯一匹配的一个纯文本块。没有整篇原子替换，绝不串行清空、重建文档。
export async function tencentEditPlan(call, id, cloud, local) {
    const before = cloud.split('\n');
    const after = local.split('\n');
    if (before.length !== after.length || /[<>]|^\s*(?:[#>`~*+-]|\d+[.)])\s/m.test(cloud + '\n' + local)) return null;
    const changes = before.flatMap((line, i) => line === after[i] ? [] : [i]);
    if (changes.length !== 1) return null;
    const index = changes[0];
    const query = before[index];
    const content = after[index];
    if (!query.trim() || !content.trim() || before.filter(line => line === query).length !== 1 || /[*_\[\]`|{}~\\]/.test(query + content)) return null;
    const { pages } = tencentResult(await call('smartcanvas.get_top_level_pages', { file_id: id }));
    if (!Array.isArray(pages) || pages.length !== 1 || !isId(pages[0]?.page_id)) return null;
    const { blocks } = tencentResult(await call('smartcanvas.find', { file_id: id, query }));
    if (!Array.isArray(blocks) || blocks.length !== 1) return null;
    const block = blocks[0];
    if (!isId(block?.id) || block.readonly || block.content !== query) return null;
    return { file_id: id, action: 'UPDATE', id: block.id, content };
}
