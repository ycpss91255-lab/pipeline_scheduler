#!/usr/bin/env python3
import sys
import time

import rclpy
from rclpy.node import Node
from rclpy.qos import (DurabilityPolicy, HistoryPolicy, QoSProfile,
                       ReliabilityPolicy)
from diagnostic_msgs.msg import KeyValue
from std_msgs.msg import String
from pipeline_scheduler_msgs.msg import (StepCommand, StepStatus, Wiring,
                                         WiringEntry)

SCHED = '/e2e/pipeline_scheduler'
CMD_QOS = QoSProfile(reliability=ReliabilityPolicy.RELIABLE,
                     durability=DurabilityPolicy.VOLATILE,
                     history=HistoryPolicy.KEEP_LAST, depth=10)
STATUS_QOS = QoSProfile(reliability=ReliabilityPolicy.RELIABLE,
                        durability=DurabilityPolicy.VOLATILE,
                        history=HistoryPolicy.KEEP_LAST, depth=100)
WIRING_QOS = QoSProfile(reliability=ReliabilityPolicy.RELIABLE,
                        durability=DurabilityPolicy.TRANSIENT_LOCAL,
                        history=HistoryPolicy.KEEP_LAST, depth=1)
DATA_QOS = QoSProfile(reliability=ReliabilityPolicy.RELIABLE,
                      durability=DurabilityPolicy.VOLATILE,
                      history=HistoryPolicy.KEEP_LAST, depth=10)

STATE = {1: 'STARTED', 2: 'DONE', 3: 'FAILED', 4: 'TIMEOUT', 5: 'SKIPPED'}
fails = 0


def ok(name):
    print(f'ok:   {name}', flush=True)


def fail(name, why):
    global fails
    fails += 1
    print(f'FAIL: {name}: {why}', flush=True)


class Fake(Node):
    def __init__(self):
        super().__init__('pipeline_scheduler', namespace='/e2e')
        self.cmd_pub = self.create_publisher(StepCommand, '~/step_command', CMD_QOS)
        self.wiring_pub = self.create_publisher(Wiring, '~/wiring', WIRING_QOS)
        self.statuses = []
        self.create_subscription(StepStatus, '~/step_status',
                                 self.statuses.append, STATUS_QOS)
        self.outputs = {}
        self.data_pubs = {}
        for name in ('seg_a', 'seg_b', 'plain', 'rewired'):
            self.data_pubs[name] = self.create_publisher(
                String, f'/e2e/{name}/in', DATA_QOS)
        for port in ('a', 'b'):
            self.data_pubs[f'seg_j_{port}'] = self.create_publisher(
                String, f'/e2e/seg_j/{port}', DATA_QOS)
        for name in ('seg_a', 'seg_b', 'seg_j', 'plain'):
            self.outputs[name] = []
            self.create_subscription(
                String, f'/e2e/{name}/out',
                lambda m, n=name: self.outputs[n].append(m.data), DATA_QOS)

    def spin_for(self, seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            rclpy.spin_once(self, timeout_sec=0.05)

    def wait(self, cond, seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if cond():
                return True
            rclpy.spin_once(self, timeout_sec=0.05)
        return cond()

    def subs(self, topic):
        return [i.node_name for i in self.get_subscriptions_info_by_topic(topic)
                if i.node_name != 'pipeline_scheduler']

    def command(self, request_id, step, mode, params=(), timeout_ms=5000,
                skipped_inputs=()):
        msg = StepCommand(request_id=request_id, step=step, mode=mode,
                          params=[KeyValue(key=k, value=v) for k, v in params],
                          timeout_ms=timeout_ms,
                          skipped_inputs=list(skipped_inputs))
        self.cmd_pub.publish(msg)

    def status_of(self, request_id):
        return [s for s in self.statuses if s.request_id == request_id]

    def send(self, port, data):
        self.data_pubs[port].publish(String(data=data))


def fmt(statuses):
    return [(s.request_id, s.step, STATE.get(s.state, s.state), s.detail,
             s.duration_ms) for s in statuses]


def check_qos(f):
    name = 'QoS of the integration package endpoints (contract 1.5)'
    want = {
        f'{SCHED}/step_command': ('sub', ReliabilityPolicy.RELIABLE, DurabilityPolicy.VOLATILE),
        f'{SCHED}/wiring': ('sub', ReliabilityPolicy.RELIABLE, DurabilityPolicy.TRANSIENT_LOCAL),
        f'{SCHED}/step_status': ('pub', ReliabilityPolicy.RELIABLE, DurabilityPolicy.VOLATILE),
    }
    bad = []
    for topic, (kind, rel, dur) in want.items():
        infos = (f.get_subscriptions_info_by_topic(topic) if kind == 'sub'
                 else f.get_publishers_info_by_topic(topic))
        infos = [i for i in infos if i.node_name == 'step_node']
        if not infos:
            bad.append(f'{topic}: no {kind} of step_node')
            continue
        q = infos[0].qos_profile
        if q.reliability != rel or q.durability != dur:
            bad.append(f'{topic}: {q.reliability.name}/{q.durability.name}, want {rel.name}/{dur.name}')
    fail(name, '; '.join(bad)) if bad else ok(name)


def main():
    rclpy.init()
    f = Fake()

    nodes = ['idle_step_node', 'join_step_node', 'step_node', 'step_node_off']
    if not f.wait(lambda: sorted(f.subs(f'{SCHED}/step_command')) == nodes
                  and sorted(f.subs(f'{SCHED}/wiring')) == nodes
                  and f.count_publishers(f'{SCHED}/step_status') >= 4, 30):
        fail('step nodes subscribe <scheduler.node>/step_command and /wiring, publish /step_status',
             f'step_command subs={f.subs(SCHED + "/step_command")} wiring subs={f.subs(SCHED + "/wiring")} '
             f'step_status pubs={f.count_publishers(SCHED + "/step_status")}')
        print(f'fake_scheduler: {fails} check(s) failed')
        return 1
    ok('step nodes subscribe <scheduler.node>/step_command and /wiring, publish /step_status')
    check_qos(f)
    f.wait(lambda: f.data_pubs['seg_a'].get_subscription_count() >= 1
           and f.data_pubs['plain'].get_subscription_count() >= 1
           and f.data_pubs['seg_j_a'].get_subscription_count() >= 1
           and f.data_pubs['seg_j_b'].get_subscription_count() >= 1, 10)

    name = 'ONCE, input never arrives -> STARTED, FAILED after timeout_ms naming the port'
    f.send('seg_a', 'r-other|X')
    f.spin_for(0.5)
    f.command('r-fail', 'seg_a', StepCommand.ONCE, timeout_ms=1000)
    f.spin_for(0.5)
    early = [STATE.get(s.state) for s in f.status_of('r-fail')]
    f.wait(lambda: len(f.status_of('r-fail')) >= 2, 10)
    got = f.status_of('r-fail')
    states = [STATE.get(s.state) for s in got]
    if early == ['STARTED'] and states == ['STARTED', 'FAILED'] and got[1].step == 'seg_a' \
            and got[1].detail == "input 'in' for request r-fail did not arrive" \
            and 900 <= got[1].duration_ms < 3000 and f.outputs['seg_a'] == []:
        ok(name)
    else:
        fail(name, f'after 0.5s={early} {fmt(got)} outputs={f.outputs["seg_a"]}')

    name = 'data before command -> STARTED, DONE, processes that request\'s input'
    f.send('seg_a', 'r-df0|WRONG0')
    f.send('seg_a', 'r-df|D1')
    f.send('seg_a', 'r-df2|WRONG2')
    f.spin_for(1.0)
    f.command('r-df', 'seg_a', StepCommand.ONCE)
    f.wait(lambda: len(f.status_of('r-df')) >= 2 and f.outputs['seg_a'], 10)
    f.spin_for(0.3)
    got = f.status_of('r-df')
    if [STATE.get(s.state) for s in got] == ['STARTED', 'DONE'] \
            and f.outputs['seg_a'] == ['processed: D1']:
        ok(name)
    else:
        fail(name, f'{fmt(got)} outputs={f.outputs["seg_a"]}')

    name = 'command before data -> STARTED, waits, DONE when its input arrives'
    f.outputs['seg_a'].clear()
    f.command('r-cf', 'seg_a', StepCommand.ONCE)
    f.spin_for(1.0)
    waiting = [STATE.get(s.state) for s in f.status_of('r-cf')]
    f.send('seg_a', 'r-cf9|WRONG')
    f.spin_for(0.3)
    f.send('seg_a', 'r-cf|C1')
    f.wait(lambda: len(f.status_of('r-cf')) >= 2 and f.outputs['seg_a'], 10)
    f.spin_for(0.3)
    got = f.status_of('r-cf')
    if waiting == ['STARTED'] and [STATE.get(s.state) for s in got] == ['STARTED', 'DONE'] \
            and got[1].duration_ms >= 1000 and f.outputs['seg_a'] == ['processed: C1']:
        ok(name)
    else:
        fail(name, f'after 1s={waiting} {fmt(got)} outputs={f.outputs["seg_a"]}')
    f.outputs['seg_a'].clear()

    name = 'ONCE -> STARTED then DONE (request_id, step, duration, stamp), output published'
    f.send('seg_a', 'r-1|A')
    f.spin_for(1.0)
    f.command('r-1', 'seg_a', StepCommand.ONCE, [('storage_level', '2')])
    f.wait(lambda: len(f.status_of('r-1')) >= 2 and 'processed: A' in f.outputs['seg_a'], 10)
    got = f.status_of('r-1')
    states = [STATE.get(s.state) for s in got]
    if (states == ['STARTED', 'DONE'] and all(s.step == 'seg_a' for s in got)
            and got[0].duration_ms == 0 and got[1].duration_ms >= got[0].duration_ms
            and got[1].stamp.sec > 0
            and (got[1].stamp.sec, got[1].stamp.nanosec) >= (got[0].stamp.sec, got[0].stamp.nanosec)
            and f.outputs['seg_a'] == ['processed: A']):
        ok(name)
    else:
        fail(name, f'{fmt(got)} outputs={f.outputs["seg_a"]}')

    name = 'StepRequest dropped without done/failed -> FAILED "dropped without result"'
    f.send('seg_a', 'r-drop|drop')
    f.spin_for(1.0)
    f.command('r-drop', 'seg_a', StepCommand.ONCE)
    f.wait(lambda: len(f.status_of('r-drop')) >= 2, 10)
    got = f.status_of('r-drop')
    if [STATE.get(s.state) for s in got] == ['STARTED', 'FAILED'] \
            and got[1].detail == 'dropped without result':
        ok(name)
    else:
        fail(name, fmt(got))

    name = 'StepRequest::done_with -> STARTED, DONE with detail "skipped: x"'
    f.send('seg_a', 'r-skip|skip:x')
    f.spin_for(1.0)
    f.command('r-skip', 'seg_a', StepCommand.ONCE)
    f.wait(lambda: len(f.status_of('r-skip')) >= 2, 10)
    got = f.status_of('r-skip')
    if [STATE.get(s.state) for s in got] == ['STARTED', 'DONE'] \
            and got[1].detail == 'skipped: x':
        ok(name)
    else:
        fail(name, fmt(got))

    name = ('ONCE with skipped_inputs -> does not wait for the skipped port, '
            'input() of it is None, names that are not ports are ignored')
    f.send('seg_j_a', 'r-j1|A1')
    f.spin_for(1.0)
    f.command('r-j1', 'seg_j', StepCommand.ONCE, timeout_ms=3000,
              skipped_inputs=['b', 'nope'])
    f.spin_for(1.0)
    early = [STATE.get(s.state) for s in f.status_of('r-j1')]
    f.wait(lambda: len(f.status_of('r-j1')) >= 2, 10)
    f.spin_for(0.3)
    got = f.status_of('r-j1')
    if early == ['STARTED', 'DONE'] and [STATE.get(s.state) for s in got] == ['STARTED', 'DONE'] \
            and got[1].step == 'seg_j' and f.outputs['seg_j'] == ['a=A1 b=none']:
        ok(name)
    else:
        fail(name, f'after 1s={early} {fmt(got)} outputs={f.outputs["seg_j"]}')

    name = 'ONCE for an unknown step -> no StepStatus'
    f.command('r-wrong', 'seg_x', StepCommand.ONCE)
    f.spin_for(2.0)
    got = f.status_of('r-wrong')
    fail(name, fmt(got)) if got else ok(name)

    name = 'mode 0 for own step -> FAILED, detail "invalid mode 0"'
    f.command('r-bad', 'seg_a', 0)
    f.wait(lambda: any(s.state == StepStatus.FAILED for s in f.status_of('r-bad')), 10)
    got = f.status_of('r-bad')
    if any(s.state == StepStatus.FAILED and 'invalid mode 0' in s.detail for s in got):
        ok(name)
    else:
        fail(name, fmt(got))

    name = 'ONCE to a node without on_command -> STARTED, FAILED "dropped without result"'
    f.command('r-idle', 'seg_c', StepCommand.ONCE)
    f.wait(lambda: len(f.status_of('r-idle')) >= 2, 10)
    got = f.status_of('r-idle')
    if [STATE.get(s.state) for s in got] == ['STARTED', 'FAILED'] \
            and got[1].step == 'seg_c' and got[1].detail == 'dropped without result':
        ok(name)
    else:
        fail(name, fmt(got))

    name = 'CONTINUOUS -> STARTED, every input processed, no end status yet'
    f.outputs['seg_a'].clear()
    f.command('r-c1', 'seg_a', StepCommand.CONTINUOUS, [('storage_level', '1')])
    f.wait(lambda: len(f.status_of('r-c1')) >= 1, 10)
    f.spin_for(0.5)
    for d in ('r-c1|c1', 'r-zzz|c2', 'c3'):
        f.send('seg_a', d)
        f.spin_for(0.3)
    f.wait(lambda: len(f.outputs['seg_a']) >= 3, 5)
    got = f.status_of('r-c1')
    if [STATE.get(s.state) for s in got] == ['STARTED'] \
            and f.outputs['seg_a'] == ['processed: c1', 'processed: c2', 'processed: c3']:
        ok(name)
    else:
        fail(name, f'{fmt(got)} outputs={f.outputs["seg_a"]}')

    name = 'ONCE during CONTINUOUS -> FAILED "step is running continuously", continuous goes on'
    f.command('r-c-once', 'seg_a', StepCommand.ONCE)
    f.wait(lambda: len(f.status_of('r-c-once')) >= 1, 10)
    got = f.status_of('r-c-once')
    if [STATE.get(s.state) for s in got] == ['FAILED'] \
            and got[0].detail == 'step is running continuously' \
            and len(f.status_of('r-c1')) == 1:
        ok(name)
    else:
        fail(name, f'{fmt(got)} r-c1={fmt(f.status_of("r-c1"))}')

    name = 'new CONTINUOUS replaces it -> old DONE, new STARTED, inputs still processed'
    f.outputs['seg_a'].clear()
    f.command('r-c2', 'seg_a', StepCommand.CONTINUOUS)
    f.wait(lambda: len(f.status_of('r-c1')) >= 2 and len(f.status_of('r-c2')) >= 1, 10)
    f.spin_for(0.5)
    f.send('seg_a', 'r-c2|c4')
    f.wait(lambda: 'processed: c4' in f.outputs['seg_a'], 5)
    old, new = f.status_of('r-c1'), f.status_of('r-c2')
    if [STATE.get(s.state) for s in old] == ['STARTED', 'DONE'] \
            and [STATE.get(s.state) for s in new] == ['STARTED'] \
            and f.outputs['seg_a'] == ['processed: c4']:
        ok(name)
    else:
        fail(name, f'old={fmt(old)} new={fmt(new)} outputs={f.outputs["seg_a"]}')

    name = 'STOP -> DONE for the continuous request, inputs no longer processed'
    f.command('r-c2', 'seg_a', StepCommand.STOP)
    f.wait(lambda: len(f.status_of('r-c2')) >= 2, 10)
    f.spin_for(0.5)
    f.outputs['seg_a'].clear()
    f.send('seg_a', 'r-c2|c5')
    f.spin_for(1.5)
    got = f.status_of('r-c2')
    if [STATE.get(s.state) for s in got] == ['STARTED', 'DONE'] \
            and got[1].duration_ms > 0 and f.outputs['seg_a'] == []:
        ok(name)
    else:
        fail(name, f'{fmt(got)} outputs={f.outputs["seg_a"]}')

    name = 'repeated CONTINUOUS with the same request_id emits no extra StepStatus'
    f.command('r-repeat', 'seg_a', StepCommand.CONTINUOUS)
    f.wait(lambda: f.status_of('r-repeat'), 10)
    f.command('r-repeat', 'seg_a', StepCommand.CONTINUOUS)
    f.command('r-probe', 'seg_a', StepCommand.ONCE)
    f.wait(lambda: f.status_of('r-probe'), 10)
    got = f.status_of('r-repeat')
    probe = f.status_of('r-probe')
    if [s.state for s in got] == [StepStatus.STARTED] \
            and [s.state for s in probe] == [StepStatus.FAILED] \
            and probe[0].detail == 'step is running continuously':
        ok(name)
    else:
        fail(name, f'{fmt(got)} probe={fmt(probe)}')
    f.command('r-repeat', 'seg_a', StepCommand.STOP)
    f.wait(lambda: any(s.state == StepStatus.DONE for s in f.status_of('r-repeat')[len(got):]), 10)

    table = Wiring(entries=[
        WiringEntry(step='seg_a', port='in', topic='/e2e/rewired/in'),
        WiringEntry(step='seg_b', port='in', topic='/e2e/rewired/in'),
        WiringEntry(step='plain', port='data', topic='/e2e/rewired/in'),
        WiringEntry(step='plain_node', port='data', topic='/e2e/rewired/in'),
    ])
    f.wiring_pub.publish(table)
    name = 'Wiring rewires seg_a input: subscribes the new topic, leaves the old'
    moved = f.wait(lambda: 'step_node' in f.subs('/e2e/rewired/in')
                   and 'step_node' not in f.subs('/e2e/seg_a/in'), 10)
    if moved:
        ok(name)
    else:
        fail(name, f'rewired subs={f.subs("/e2e/rewired/in")} old subs={f.subs("/e2e/seg_a/in")}')

    name = 'after Wiring: data on the new topic is processed, the old topic is not received'
    f.wait(lambda: f.data_pubs['rewired'].get_subscription_count() >= 1, 5)
    f.outputs['seg_a'].clear()
    f.send('seg_a', 'r-2|OLD')
    f.spin_for(0.5)
    f.send('rewired', 'r-2|NEW')
    f.spin_for(1.0)
    f.command('r-2', 'seg_a', StepCommand.ONCE)
    f.wait(lambda: any(s.state == StepStatus.DONE for s in f.status_of('r-2')), 10)
    f.spin_for(0.5)
    got = f.status_of('r-2')
    if [STATE.get(s.state) for s in got] == ['STARTED', 'DONE'] \
            and f.outputs['seg_a'] == ['processed: NEW']:
        ok(name)
    else:
        fail(name, f'{fmt(got)} outputs={f.outputs["seg_a"]}')

    name = 'scheduler.wiring.enabled=false: Wiring does not move seg_b'
    f.spin_for(2.0)
    subs_new, subs_old = f.subs('/e2e/rewired/in'), f.subs('/e2e/seg_b/in')
    if 'step_node_off' in subs_old and 'step_node_off' not in subs_new:
        ok(name)
    else:
        fail(name, f'seg_b old subs={subs_old} rewired subs={subs_new}')

    name = 'node without the package: Wiring changes nothing, data still flows'
    subs_new, subs_old = f.subs('/e2e/rewired/in'), f.subs('/e2e/plain/in')
    f.send('plain', 'P')
    f.wait(lambda: 'processed: P' in f.outputs['plain'], 5)
    if 'plain_node' in subs_old and 'plain_node' not in subs_new \
            and f.outputs['plain'] == ['processed: P']:
        ok(name)
    else:
        fail(name, f'plain subs={subs_old} rewired subs={subs_new} outputs={f.outputs["plain"]}')

    f.destroy_node()
    rclpy.shutdown()
    print(f'fake_scheduler: {fails} check(s) failed' if fails else 'fake_scheduler: all checks passed')
    return 1 if fails else 0


if __name__ == '__main__':
    sys.exit(main())
