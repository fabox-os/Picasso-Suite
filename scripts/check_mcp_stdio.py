#!/usr/bin/env python3
"""Smoke-test the shipped bridge, without an AI account, in an isolated disposable project."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    if len(sys.argv) != 2:
        raise SystemExit('usage: check_mcp_stdio.py /path/to/picasso-bridge')
    with tempfile.TemporaryDirectory(prefix='picasso-mcp-package-') as workspace:
        def request(i, method, params):
            return {'jsonrpc': '2.0', 'id': i, 'method': method, 'params': params}
        requests = [
            request(1, 'initialize', {'protocolVersion': '2025-06-18', 'capabilities': {},
                                      'clientInfo': {'name': 'package-smoke', 'version': '1'}}),
            {'jsonrpc': '2.0', 'method': 'notifications/initialized'},
            request(2, 'tools/list', {}),
            request(3, 'tools/call', {'name': 'create_project', 'arguments': {'name': 'Packaged bridge smoke'}}),
            request(4, 'tools/call', {'name': 'inspect_project', 'arguments': {}}),
            request(5, 'tools/call', {'name': 'list_edit_commands', 'arguments': {'limit': 1}}),
            request(6, 'tools/call', {'name': 'list_edit_commands', 'arguments': {'category':'timeline','search':'place_source_range'}}),
            request(7, 'tools/call', {'name': 'list_edit_commands', 'arguments': {'category':'timeline','search':'ripple_overwrite'}}),
            request(8, 'tools/call', {'name': 'speech_recognition_status', 'arguments': {}}),
        ]
        run = subprocess.run([sys.argv[1], 'mcp', '--workspace', workspace],
                             input=''.join(json.dumps(r)+'\n' for r in requests),
                             capture_output=True, text=True, encoding='utf-8', timeout=45)
        if run.returncode != 0:
            raise RuntimeError(f'MCP process failed ({run.returncode}): {run.stderr[-2000:]}')
        replies = [json.loads(line) for line in run.stdout.splitlines() if line.strip()]
        results = {r['id']:r['result'] for r in replies if 'result' in r}
        assert set(results) == set(range(1,9)), replies
        assert results[1]['protocolVersion'] == '2025-06-18', results[1]
        tools = {t['name'] for t in results[2]['tools']}
        assert len(tools) == len(results[2]['tools']), 'duplicate tool names'
        assert {'inspect_project','apply_edits','preview_edits','save_project','export_video', 'list_edit_commands', 'edit_timeline', 'edit_audio', 'edit_color', 'edit_project_media', 'export_edit_request', 'import_still', 'import_pcm_wav', 'export_timeline_wav', 'inspect_interchange', 'create_caption_track', 'speech_recognition_status'} <= tools, tools
        for i in [3,4]:
            assert not results[i]['isError'], results[i]
            assert 'revision' in json.loads(results[i]['content'][0]['text'])
        assert not results[5]['isError'], results[5]
        count = json.loads(results[5]['content'][0]['text'])['total']
        assert count >= 98, count
        for i,name in [(6,'place_source_range'),(7,'ripple_overwrite')]:
            assert not results[i]['isError'], results[i]
            item=json.loads(results[i]['content'][0]['text'])['items'][0]
            assert item['command']==name and item['category']=='timeline', item
            assert 'source_in' in item['schema']['properties'], item
        assert not results[8]['isError'], results[8]
        speech=json.loads(results[8]['content'][0]['text'])
        assert isinstance(speech['configured'],bool), speech
        assert ('transcribe_timeline_audio' in tools)==speech['configured'], speech
        assert not list(Path(workspace).iterdir()), 'unsaved project wrote files unexpectedly'
        print(f'Packaged MCP bridge: protocol, {len(tools)} tools, {count} native edit commands and real project creation verified')

if __name__ == '__main__':
    main()
