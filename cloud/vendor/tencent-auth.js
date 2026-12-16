// Adapted for Forge Studio from dsh-novel-forge (Apache-2.0). See NOTICE.
// While the panel is open, check the same pending attempt. Reopening the sheet never rotates the browser code.
import { randomBytes, randomUUID } from 'node:crypto';
import { setTimeout as wait } from 'node:timers/promises';
import { TENCENT_AUTH, tencentError } from './tencent.js';

export function createTencentAuth() {
    const attempts = new Map();
    const expired = '授权链接已失效，请取消本次授权再重新打开浏览器';
    function current() {
        for (const [id, attempt] of attempts) {
            if (attempt.expires <= Date.now()) attempts.delete(id);
        }
        const last = Array.from(attempts.values()).at(-1);
        return last && { name: last.name, id: last.id };
    }
    function start(name, resume) {
        current();
        let attempt = Array.from(attempts.values()).find(a => a.name === name);
        if (resume && attempt?.id !== resume) throw new Error(expired);
        if (!attempt) {
            if (attempts.size >= 16) throw new Error('等待授权的连接过多，请稍后再试');
            attempt = { name, id: randomUUID(), code: randomBytes(8).toString('hex'), expires: Date.now() + 600000 };
            attempts.set(attempt.id, attempt);
        }
        return { name, id: attempt.id, url: `${TENCENT_AUTH}&authType=1&code=${attempt.code}&mcp_source=desktop` };
    }
    function cancel(name, id) {
        if (attempts.get(id)?.name === name) attempts.delete(id);
    }
    async function finish(name, id, poll = false) {
        const attempt = attempts.get(id);
        const valid = () => {
            if (!attempt || attempt.name !== name || attempts.get(id) !== attempt || Date.now() >= attempt.expires) {
                throw new Error(expired);
            }
        };
        valid();
        if (attempt.busy) throw new Error('正在查询本次授权，请稍候');
        if (attempt.token) return attempt.token;
        attempt.busy = true;
        try {
            const signal = AbortSignal.timeout(poll ? 4000 : 10000);
            for (const delay of (poll ? [0] : [0, 800, 1500, 2500])) {
                if (delay) await wait(delay);
                valid();
                let result;
                try {
                    const response = await fetch(`https://docs.qq.com/oauth/v2/mcp/token/get?code=${attempt.code}`, {
                        redirect: 'error', cache: 'no-store', signal,
                    });
                    if (!response.ok) throw new Error();
                    result = await response.json();
                } catch {
                    throw new Error('未能连接腾讯文档授权服务，请稍后重试或使用个人 Token');
                }
                valid();
                if (Number(result?.ret) === 11510) continue;
                const token = result?.data?.token;
                if ((result?.ret != null && Number(result.ret) !== 0) || typeof token !== 'string' || !token || token === 'null') {
                    throw new Error(tencentError(result?.ret) || '未取得腾讯文档授权，请取消后重试或使用个人 Token');
                }
                // A failed local file write can be retried without redeeming a one-time code twice.
                attempt.token = token;
                return token;
            }
            if (poll) return null;
            throw new Error('腾讯文档尚未确认本次授权。请重新打开同一授权页核对，或改用个人 Token。');
        } finally {
            attempt.busy = false;
        }
    }
    return { start, finish, cancel, current };
}
