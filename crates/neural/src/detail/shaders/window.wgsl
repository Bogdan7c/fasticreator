// Свёртка окном. Одно вычисление ведёт четыре точки подряд и четыре выхода: соседние точки смотрят почти на одно и то
// же, и каждый вес, прочитанный однажды, служит всем четырём. Группа — восемь таких четвёрок на восемь выходов.
const LINE = SIDE + 3u;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let block = group.x / ACROSS * 8u + local / 8u;
    let quad = group.x % ACROSS * 8u + local % 8u;
    if block >= BLOCKS * HEIGHT || quad >= OUTPUTS { return; }
    let left = block % BLOCKS * 4u;
    let row = block / BLOCKS;
    var sums = array<vec4f, 4>(bias[quad], bias[quad], bias[quad], bias[quad]);
    if quad < SEES {
        for (var k = 0u; k < INPUTS; k++) {
            for (var y = 0u; y < SIDE; y++) {
                let down = i32(row + y) - REACH;
                if down < 0 || down >= i32(HEIGHT) { continue; }
                var line: array<vec4f, LINE>;
                for (var x = 0u; x < LINE; x++) {
                    let across = i32(left + x) - REACH;
                    if across >= 0 && across < i32(WIDTH) {
                        line[x] = source[source_start + (u32(down) * WIDTH + u32(across)) * STRIDE + k];
                    }
                }
                for (var x = 0u; x < SIDE; x++) {
                    let at = (((quad * INPUTS + k) * SIDE + y) * SIDE + x) * 2u;
                    let near = weight[at];
                    let far = weight[at + 1u];
                    let table = mat4x4f(
                        vec4f(unpack2x16float(near.x), unpack2x16float(near.y)),
                        vec4f(unpack2x16float(near.z), unpack2x16float(near.w)),
                        vec4f(unpack2x16float(far.x), unpack2x16float(far.y)),
                        vec4f(unpack2x16float(far.z), unpack2x16float(far.w)));
                    sums[0] += table * line[x];
                    sums[1] += table * line[x + 1u];
                    sums[2] += table * line[x + 2u];
                    sums[3] += table * line[x + 3u];
                }
            }
        }
    }
    for (var i = 0u; i < 4u; i++) {
        if left + i >= WIDTH { break; }
        let place = row * WIDTH + left + i;
        let answer = finished(sums[i], place, quad);
        let to = result_start + (place * OUTPUTS + quad) * 4u;
        for (var lane = 0u; lane < 4u; lane++) { result[to + lane] = answer[lane]; }
    }
}
