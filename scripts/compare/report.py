"""Build the self-contained 1.2.0 comparison and an auditable data archive."""
import base64
import csv
import hashlib
import json
from pathlib import Path
import sys
from zipfile import ZipFile, ZIP_DEFLATED
from decimal import Decimal, ROUND_HALF_UP

HERE = Path(__file__).parent
OUT = Path(sys.argv[1])
DATA = OUT / 'data'
d = json.loads((OUT / 'summary.json').read_text(encoding='utf8'))
cs = d['desktop']['csharp']
rs = d['desktop']['rust']
b = d['frames']
p = d['package']
m = p['migration']
s = d['sensors']
v = d['video']
phases = {'cold-tray': '初始托盘', 'overview': '概览', 'editor': '编辑器', 'hidden': '再次收起'}
themes = {'overview': '总览', 'game': '游戏', 'horizon': '地平线', 'aurora': '极光'}

# Editorial text is tied to this test campaign. Keep future runs separate.
if not (p['version'] == '1.2.0' and d['manifest']['legacy'].startswith('0.2.0+ec2ebfc') and
        d['manifest']['measured'].startswith('2026-12-30') and d['manifest']['phaseSeconds'] == 8 and
        d['manifest']['rounds'] == 5 and d['manifest']['frames'] == 1000 and
        all(row['equal'] for row in b.values()) and d['tests'] == 55 and m['total'] == 20):
    raise ValueError('Update the report commentary before using a different campaign')


def fmt(n, places=2):
    return str(Decimal(str(n)).quantize(Decimal('1').scaleb(-places), rounding=ROUND_HALF_UP))


def table(headers, groups):
    return '\n'.join('| ' + ' | '.join(row) + ' |' for row in [headers, ['---'] * len(headers), *groups])


memory = []
resource = []
with (OUT / 'desktop.csv').open('w', encoding='utf-8-sig', newline='') as stream:
    writer = csv.writer(stream)
    writer.writerow(['phase','engine','ws_mib','ws_min','ws_max','private_mib','cpu_pct_machine','handles'])
    for key, name in phases.items():
        a, r = cs[key], rs[key]
        red = d['reductions'][key]
        memory.append([name, fmt(a['ws_mib']), fmt(r['ws_mib']), fmt(red['ws_mib'], 1)+'%',
                       fmt(a['private_mib']), fmt(r['private_mib']), fmt(red['private_mib'], 1)+'%'])
        resource.append([name, fmt(a['cpu_pct'], 3)+'%', fmt(r['cpu_pct'], 3)+'%', str(int(a['handles'])), str(int(r['handles']))])
        for engine, item in [('csharp', a), ('rust', r)]:
            writer.writerow([key, engine, item['ws_mib'], *item['ws_mib_range'], item['private_mib'], item['cpu_pct'], int(item['handles'])])
bench = []
for key, name in themes.items():
    row = b[key]
    bench.append([name, fmt(row['csharp']['mean_ms'], 4), fmt(row['rust']['mean_ms'], 4), fmt(row['mean_ms_pct'], 1)+'%',
                  fmt(row['csharp']['p95_ms'], 4), fmt(row['rust']['p95_ms'], 4), fmt(row['over16_pct'])+'%'])

features = [
    ['概览与预览', '停推显示已停止，有启动按钮和 CPU、GPU、内存读数', '停推仍能预览，增加趋势、缺读数提示和渲染耗时', '截图'],
    ['主题库', '选中缩略图后从底栏编辑或应用', '卡片可直接编辑、复制、应用，支持搜索、分类与旧版导入', '截图'],
    ['图层编辑', '三栏、拖动、缩放、复制、方向键、50 步撤销、样例与实时切换', '保留这些操作，提供吸附、草稿恢复和旧绑定替换，默认实时', '截图与源码'],
    ['小窗口', 'WPF 声明的最小窗口为 758 × 535', '最小内容区为 860 × 560，窄窗切换图标导航，部分内容需滚动', '源码与截图'],
    ['传感器', '系统计数器与 LibreHardwareMonitor，保留 lhm.* 原始项', 'Windows、AMD ADLX、PawnIO，逻辑盘有 IOPS 和延迟。缺少 lhm.* 原始映射', '普通权限枚举'],
    ['游戏帧率', 'PresentMon、前台跟随、固定程序、1% Low', '支持同类采集，可从窗口列表选择程序。只验证了 CSV 回放', '源码与回放'],
    ['媒体与图层', '六类图层，图片、GIF、视频和程序化背景', '六类图层，流式 GIF 和视频帧序列。测试样本含 8 个序列', '源码与迁移'],
    ['旧主题迁移', '原有 JSON 与素材为本次样本', '可预演、备份、跳过已存在的内容，复用四个内置主题。设置和自启独立', '实测与源码'],
    ['运行诊断', '设置页提供诊断、复制信息和日志目录', '独立日志页可搜索，列出工作集、私有提交和句柄', '截图'],
    ['托盘与自启', '托盘、单实例，识别已有 Windows 启动任务', '独立互斥体和当前用户自启项，收起释放绘制资源', '源码与采样'],
    ['PM53 显示', '具备 RGB565、去重、保活、重连和 JPEG 编码路径', '实装 PM53 SUB0 的 RGB565、去重、保活及重试。其他型号和 JPEG 输出受限', '离线编码与源码'],
]

intro = ('Rust 1.2.0 的桌面内存和四套主题的离线帧耗时均低于 C# 0.2.0。'
         '离线预览、主题操作和日志排查更直接。原版仍有更广的传感器覆盖和更小的窗口下限。'
         '现阶段适合试用 Rust 做预览与编辑，暂时保留 C# 作为真机回退版本。')
method = ('Windows 10.0.26300.0，Ryzen 7 9800X3D，16 个逻辑处理器，125% 缩放，普通权限。'
          '参照端为 ec2ebfc 对应的 .NET 9 Release 程序集。测试驱动只在独立 WPF 副本中加载，Rust 使用原生 Release 程序的采样模式。'
          '两端依次启动，使用隔离目录，保留原有用户进程。未打开真实 HID，未为对照进程启动 PresentMon。')
foot = ('C# 停推时概览停止预览，编辑器默认显示样例。Rust 概览继续本机绘制，编辑器实时采样。'
        '这是两端默认工作负载的对照，包含不同的数据源和界面行为，无法把差距全部归因于编程语言。')
notes = [
    '同一阶段取最后 4 秒的中位数，再取三轮中位数。工作集含驻留的共享页，私有提交含未驻留的私有页，两者不能相加。',
    '全机 CPU 占比按进程 CPU 时间差除以实际墙钟时间和 16。初始托盘取首末采样，后续取前一阶段结束到本阶段结束，含页面切换。0.000% 表示在计时粒度内未观察到增长。',
    '同一份主题 JSON 经 SHA256 校验。两端固定示例读数和时间，320 × 240，虚拟时间每帧推进 50 ms。计时含绘制、帧头、90° 旋转、Bayer 抖动和 RGB565 小端编码，排除 PNG 保存、采集和 USB。',
    '每主题五轮，交替运行顺序，每轮预热 100 帧后测 1,000 帧。每轮从小到大排序取第 950 个样本为 P95，分别汇总五轮的均值与 P95 中位数。百分比基于未舍入的数值。',
    'WPF 传感器页未取得可靠截图，改为直接请求全量采集快照。Rust 的普通权限截图和紧凑截图分别启用和关闭硬件遥测。两端截图时刻不同，截图里的瞬时读数不作性能样本。',
]
summary = f'''# OpenTRCC 客户端对比报告

2026-12-30 · C# 0.2.0 ({d['manifest']['legacy'].split('+')[1][:7]}) 与 Rust 1.2.0 · Windows x64

{intro}

[交互报告与界面截图](OpenTRCC-comparison.html) · [逐项汇总](summary.json) · [桌面指标](desktop.csv) · [原始证据](OpenTRCC-evidence-1.2.0.zip)

## 1　桌面性能

三轮同机实测。每轮各阶段 8 秒，约每 250 ms 采样。内存单位为 MiB，降幅相对 C#。

{table(['场景','C# 工作集','Rust 工作集','降幅','C# 私有提交','Rust 私有提交','降幅'],memory)}

{table(['场景','C# 全机 CPU','Rust 全机 CPU','C# 句柄','Rust 句柄'],resource)}

{foot}

进程创建到首条托盘记录的中位数为 C# {fmt(cs['cold-tray']['first_ms'])} ms、Rust {fmt(rs['cold-tray']['first_ms'])} ms。两端的首条记录范围分别为 293–2,112 ms 和 79–224 ms，采样点不同，不能代表首个窗口可操作的时间。

本次从同一 C# 提交另行生成自包含 x64 单文件发布包，ZIP 为 {fmt(d['reference']['size']/2**20)} MiB，含 .NET 运行时、符号文件和 PresentMon。Rust ZIP 为 {fmt(p['archive_bytes']/2**20)} MiB，含客户端、Probe、PresentMon、PawnIO 模块、主题和文档。包内组件不同。

### 与 Rust 1.1.0 的变化

前版只有一轮记录，供判断回归方向。两版编辑器工作集从 {fmt(d['previous']['editor']['ws_mib'])} 增至 {fmt(rs['editor']['ws_mib'])} MiB，收起后从 {fmt(d['previous']['hidden']['ws_mib'])} 增至 {fmt(rs['hidden']['ws_mib'])} MiB。1.2.0 恢复了编辑器可见绑定的实时采集，增加传感器目录，未单独分解每项改动的成本。40 秒极光模拟阶段帧处理 P95 从 {d['previous']['animation']['frame_p95_ms']} 降到 {rs['animation']['frame_p95_ms']} ms。

## 2　离线渲染与编码

每帧耗时单位为 ms。右列比较两端最后一帧 PNG 中任一 RGB 通道差值大于 16 的像素比例，阈值用于描述差异，不能衡量主观画质。

{table(['主题','C# 均值','Rust 均值','均值降幅','C# P95','Rust P95','像素差值 > 16'],bench)}

同一输入图分别编码时，四组各 154,112 字节的 PM53 数据包完全一致。独立渲染仍有文字边缘和渐变差异。地平线的像素差异最大。生成或编码耗时不能推算面板帧率。

### 120 秒视频序列模拟

Rust 使用 600 帧、320 × 180、20 fps 的 JPEG 序列，其中 131 对相邻文件内容相同。阶段内渲染 {v['rendered']:,} 帧，模拟发送 {v['sent']:,} 帧，分别为 {v['rendered_s']:.2f} 和 {v['sent_s']:.2f} 帧/秒。存在重复画面和发送去重，两个计数的差值不能直接视为丢帧。帧处理 P95 为 {v['frame_p95_ms']} ms，全机 CPU 约 {v['cpu_pct']:.3f}%。前后各 10 秒的工作集中位数从 {v['start']['ws_mib']:.2f} 变为 {v['end']['ws_mib']:.2f} MiB，私有提交从 {v['start']['private_mib']:.2f} 变为 {v['end']['private_mib']:.2f} MiB，句柄从 {v['start']['handles']:.0f} 变为 {v['end']['handles']:.0f}。该短测无法证明长时间稳定性。

## 3　界面与功能

{table(['项目','C# 0.2.0','Rust 1.2.0','依据'],features)}

### 传感器与迁移

C# 原始描述 {s['csharp']['total']} 项，有值 {s['csharp']['available']} 项。Rust 原始描述 {s['rust']['total']} 项，有值 {s['rust']['available']} 项。去掉所有 fps.* 后分别有 {s['csharp']['read']}/{s['csharp']['nonfps']} 和 {s['rust']['read']}/{s['rust']['nonfps']} 项有值。共同 ID {len(s['ids'])} 项，两端都有值 {len(s['available'])} 项。原版有 {s['csharp']['lhm']} 个 lhm.* 描述。两端命名与粒度不同，描述数不等于独立物理传感器数。Rust 在三块逻辑盘上新增的 {s['rust']['disk_io']} 个 I/O 项均有值。ADLX 可用，普通权限 PawnIO 返回 0x80070005。两端的 cpu.temp.package 和 cpu.power.package 都缺读数。

解压发布包并在隔离目录迁移本机安装目录的 {m['total']} 套主题。导入 {m['imported']} 套，复用 {m['skipped']} 套，复制 {m['files']:,} 个素材文件，共 {m['bytes']:,} 字节，错误 {m['errors']}。全部生成标准帧包，{m['animated']} 套被标为动态。涉及 8 个传感器绑定及日期、时间，均能识别。本次未取得 {', '.join(s['missing'])} 的值。逐帧画面一致性和任意第三方主题仍未覆盖。

## 4　方法与下一步

{method}

''' + '\n'.join('- '+item for item in notes) + f'''

优先补测 PM53 的握手、方向、静态保活、断连恢复和连续推送，再验证有权限的 CPU 读数与真实游戏 FPS / 1% Low。随后补足旧传感器映射、小窗口和键盘可访问性。原客户端、自启动任务和个人数据未替换。

Rust 工作区 {d['tests']} 项测试通过。解压包的 doctor、内置主题渲染、六页截图及 10 条 PresentMon 帧记录回放均已运行。该小样本不足以测量 1% Low。

Rust ZIP SHA256 为 {p['archive_sha256']}。
'''
(OUT / 'README.md').write_text(summary, encoding='utf8')

images = {i.stem: 'data:image/png;base64,' + base64.b64encode(i.read_bytes()).decode('ascii')
          for i in sorted((DATA / 'images').glob('*.png'))}
if len(images) != 24:
    raise ValueError('Expected 16 desktop captures and 8 theme renders')
page = (HERE / 'report.html.in').read_text(encoding='utf8')
d['availability'] = {e: json.loads((DATA / (e + '-ids.json')).read_text(encoding='utf-8-sig'))['available'] for e in ['rust', 'csharp']}
page = page.replace('@@DATA@@', json.dumps(dict(**d, phases=phases, themes=themes, features=features,
                    intro=intro, method=method, notes=notes, foot=foot, images=images),
                    ensure_ascii=False, separators=(',', ':')).replace('<', r'\u003c'))
(OUT / 'OpenTRCC-comparison.html').write_text(page, encoding='utf8')
with ZipFile(OUT / 'OpenTRCC-evidence-1.2.0.zip', 'w', compression=ZIP_DEFLATED) as bundle:
    for path in sorted(DATA.iterdir()):
        if path.is_file() and path.suffix in ['.csv', '.json', '.txt']:
            bundle.write(path, path.relative_to(OUT))
    for name in images:
        path = DATA / 'images' / (name + '.png')
        bundle.write(path, path.relative_to(OUT))
    for name in ['desktop.csv', 'summary.json', 'README.md', 'REPRODUCE.md','OpenTRCC-comparison.html']:
        bundle.write(OUT / name, name)
    for name in ['summarize.py','report.py','report.html.in','Program.cs','Legacy.csproj','Verify-Package.ps1']:
        bundle.write(HERE / name, 'scripts/compare/' + name)
    bundle.write(HERE.parent / 'compare.ps1', 'scripts/compare.ps1')
with (OUT / 'SHA256SUMS.txt').open('w', encoding='ascii') as hashes:
    for name in ['OpenTRCC-comparison.html','OpenTRCC-evidence-1.2.0.zip','README.md','desktop.csv','summary.json']:
        print(hashlib.sha256((OUT / name).read_bytes()).hexdigest(), name, sep='  ', file=hashes)
