package engine

import "core:encoding/json"
import "core:fmt"
import "core:log"
import "core:os"
import "core:strings"
import "core:time"
import "vendor:glfw"

EVENT_QUEUE_CAPACITY            :: 4096
EVENTS_BUFFER_FLUSH_BYTES       :: 32 * 1024
EVENTS_BUFFER_FLUSH_INTERVAL_MS :: 1000.0

EventType :: enum {
	KeyPress,
	KeyRelease,
	MouseMove,
	MouseButton,
	CloseRequested,
	TeleportTo,
	LookAt,
	AddBlock,
	RemoveBlock,
	Wait,
	ToggleTelemetry,
	TelemetrySnapshot,
}

KeyPayload :: struct {
	key:      i32,
	scancode: i32,
	duration: f64,
}

MouseMovePayload :: struct {
	dx: f32,
	dy: f32,
}

MouseButtonPayload :: struct {
	button: i32,
	press:  bool,
}

Vec3fPayload :: struct {
	v: [3]f32,
}

Vec3iPayload :: struct {
	v:        [3]i32,
	block_id: u32,
}

WaitPayload :: struct {
	seconds: f64,
}

EventPayload :: union {
	KeyPayload,
	MouseMovePayload,
	MouseButtonPayload,
	Vec3fPayload,
	Vec3iPayload,
	WaitPayload,
	struct {},
}

Event :: struct {
	t:       f64,
	type:    EventType,
	payload: EventPayload,
}

@(private)
JsonEvent :: struct {
	t:        f64           `json:"t"`,
	type:     string        `json:"type"`,
	key:      Maybe(i32)    `json:"key"`,
	key_name: string        `json:"key_name"`,
	duration: Maybe(f64)    `json:"duration"`,
	dx:       Maybe(f64)    `json:"dx"`,
	dy:       Maybe(f64)    `json:"dy"`,
	button:   Maybe(i32)    `json:"button"`,
	action:   Maybe(string) `json:"action"`,
	position: Maybe([]f64)  `json:"position"`,
	target:   Maybe([]f64)  `json:"target"`,
	block_id: Maybe(u32)    `json:"block_id"`,
	seconds:  Maybe(f64)    `json:"seconds"`,
}

full_teardown: bool
disable_async_compute_flag: bool

@(private)
events_state: struct {
	start_time_seconds:    f64,
	queue:                 [EVENT_QUEUE_CAPACITY]Event,
	head_index:            int,
	tail_index:            int,
	overflow_count:        u64,
	overflow_warned:       bool,
	pressed_keys:          map[i32]bool,
	scheduled_releases:    map[i32]f64,
	handlers:              map[EventType]proc(Event),
	record_enabled:        bool,
	record_path:           string,
	record_file:           ^os.File,
	record_buffer:         strings.Builder,
	last_record_flush:     time.Tick,
	replay_path:           string,
	replay_events:         []Event,
	replay_cursor:         int,
	replay_hold_until:     f64,
	replay_dispatched:     u64,
	replay_skipped:        u64,
	replay_finished:       bool,
	replay_finish_time:    f64,
	exit_after_replay:     bool,
}

events_init :: proc() {
	events_state.record_enabled = true
	strings.builder_init_len_cap(&events_state.record_buffer, 0, 64 * 1024)
	events_state.last_record_flush = time.tick_now()
	events_state.pressed_keys = make(map[i32]bool)
	events_state.scheduled_releases = make(map[i32]f64)
	events_state.handlers = make(map[EventType]proc(Event))

	arguments := os.args
	record_explicit := false
	for argument_index := 1; argument_index < len(arguments); argument_index += 1 {
		switch arguments[argument_index] {
		case "--record":
			if argument_index + 1 < len(arguments) {
				events_state.record_path = arguments[argument_index + 1]
				record_explicit = true
				argument_index += 1
			} else {
				log.error("Flag --record exige um caminho")
				os.exit(1)
			}
		case "--no-record":
			events_state.record_enabled = false
		case "--replay":
			if argument_index + 1 < len(arguments) {
				events_state.replay_path = arguments[argument_index + 1]
				argument_index += 1
			} else {
				log.error("Flag --replay exige um caminho")
				os.exit(1)
			}
		case "--exit-after-replay":
			events_state.exit_after_replay = true
		case "--full-teardown":
			full_teardown = true
		case "--no-async-compute":
			disable_async_compute_flag = true
		case "--config":
			if argument_index + 1 < len(arguments) {
				config_path = arguments[argument_index + 1]
				argument_index += 1
			} else {
				log.error("Flag --config exige um caminho")
				os.exit(1)
			}
		case "--pack":
			if argument_index + 1 < len(arguments) {
				pack_path_override = arguments[argument_index + 1]
				argument_index += 1
			} else {
				log.error("Flag --pack exige um caminho")
				os.exit(1)
			}
		}
	}
	if record_explicit {
		if !events_state.record_enabled {
			log.warn("Flags conflitantes --no-record + --record; --record vence")
		}
		events_state.record_enabled = true
	}

	if events_state.replay_path != "" {
		events_load_replay(events_state.replay_path)
	}
}

events_destroy :: proc() {
	events_flush()
	if events_state.record_file != nil {
		os.close(events_state.record_file)
		events_state.record_file = nil
	}
	strings.builder_destroy(&events_state.record_buffer)
	delete(events_state.pressed_keys)
	delete(events_state.scheduled_releases)
	delete(events_state.handlers)
	delete(events_state.replay_events)
}

events_reset_clock :: proc() {
	events_state.start_time_seconds = glfw.GetTime()
	if events_state.record_enabled {
		events_recorder_open()
	}
}

events_push_now :: proc "contextless" (type: EventType, payload: EventPayload) {
	events_push(Event{t = events_now(), type = type, payload = payload})
}

events_time_now :: proc() -> f64 {
	return events_now()
}

events_emit :: proc(type: EventType, payload: EventPayload) {
	events_push(Event{t = events_now(), type = type, payload = payload})
}

events_register :: proc(types: []EventType, handler: proc(Event)) {
	for event_type in types {
		events_state.handlers[event_type] = handler
	}
}

events_is_pressed :: proc(key: i32) -> bool {
	return events_state.pressed_keys[key]
}

events_drain :: proc() {
	drain_time := events_now()

	for key, until_time in events_state.scheduled_releases {
		if until_time <= drain_time {
			events_push(Event{t = drain_time, type = .KeyRelease, payload = KeyPayload{key = key, duration = -1}})
			delete_key(&events_state.scheduled_releases, key)
		}
	}

	if events_state.overflow_count > 0 && !events_state.overflow_warned {
		log.warnf("Fila de eventos em overflow; {} eventos descartados", events_state.overflow_count)
		events_state.overflow_warned = true
	}

	ZoneN("drain")
	for events_state.head_index != events_state.tail_index {
		event := events_state.queue[events_state.head_index]
		events_state.head_index = (events_state.head_index + 1) % EVENT_QUEUE_CAPACITY

		events_record_line(event)
		events_apply_key_state(event, drain_time)

		if handler, ok := events_state.handlers[event.type]; ok {
			handler(event)
		}
	}

	if events_state.record_enabled &&
	   events_state.record_file != nil &&
	   strings.builder_len(events_state.record_buffer) > 0 {
		elapsed_ms := time.duration_milliseconds(time.tick_since(events_state.last_record_flush))
		if strings.builder_len(events_state.record_buffer) >= EVENTS_BUFFER_FLUSH_BYTES ||
		   elapsed_ms >= EVENTS_BUFFER_FLUSH_INTERVAL_MS {
			events_flush_buffer(false)
		}
	}
}

events_flush :: proc() {
	events_flush_buffer(true)
}

events_replay_feed :: proc(current_time_seconds: f64) {
	if events_state.replay_path == "" || events_state.replay_finished {
		return
	}

	ZoneN("replay_cursor")
	for events_state.replay_cursor < len(events_state.replay_events) {
		event := events_state.replay_events[events_state.replay_cursor]
		if event.t > current_time_seconds {
			break
		}
		if event.t < events_state.replay_hold_until && current_time_seconds < events_state.replay_hold_until {
			break
		}

		events_state.replay_cursor += 1
		events_state.replay_dispatched += 1
		events_push(Event{t = events_now(), type = event.type, payload = event.payload})
		if wait_payload, is_wait := event.payload.(WaitPayload); is_wait {
			events_state.replay_hold_until = event.t + wait_payload.seconds
		}
	}

	if events_state.replay_cursor >= len(events_state.replay_events) {
		events_state.replay_finished = true
		events_state.replay_finish_time = current_time_seconds
		ignored_count := len(events_state.replay_events) - events_state.replay_cursor
		log.infof(
			"REPLAY SUMMARY: despachados={}, pulados(linhas)={}, ignorados(aguardando)={}, duração={}s",
			events_state.replay_dispatched,
			events_state.replay_skipped,
			ignored_count,
			fmt.tprintf("%.3f", current_time_seconds),
		)
	}
}

events_replay_is_finished :: proc() -> bool {
	return events_state.replay_finished
}

events_should_exit_after_replay :: proc() -> bool {
	return events_state.exit_after_replay && events_state.replay_finished
}

@(private)
events_apply_key_state :: proc(event: Event, drain_time: f64) {
	key_payload, is_key := event.payload.(KeyPayload)
	if !is_key do return
	#partial switch event.type {
	case .KeyPress:
		events_state.pressed_keys[key_payload.key] = true
		if key_payload.duration >= 0 {
			events_state.scheduled_releases[key_payload.key] = drain_time + key_payload.duration
		}
	case .KeyRelease:
		events_state.pressed_keys[key_payload.key] = false
		delete_key(&events_state.scheduled_releases, key_payload.key)
	case:
	}
}

@(private)
events_parse_line :: proc(line: string) -> (Event, bool) {
	json_item := JsonEvent{}
	unmarshal_error := json.unmarshal(transmute([]byte)line, &json_item)
	if unmarshal_error != nil do return {}, false

	event_type, known := event_type_from_name(json_item.type)
	if !known do return {}, false

	parsed_event := Event{t = json_item.t, type = event_type}
	switch event_type {
	case .KeyPress, .KeyRelease:
		key_code, ok := json_item.key.(i32)
		if !ok do return {}, false
		duration_value := f64(-1)
		if duration_override, has_duration := json_item.duration.(f64); has_duration {
			duration_value = duration_override
		}
		parsed_event.payload = KeyPayload{key = key_code, duration = duration_value}
	case .MouseMove:
		delta_x, ok_x := json_item.dx.(f64)
		delta_y, ok_y := json_item.dy.(f64)
		if !ok_x || !ok_y do return {}, false
		parsed_event.payload = MouseMovePayload{dx = f32(delta_x), dy = f32(delta_y)}
	case .MouseButton:
		button_code, ok_button := json_item.button.(i32)
		action_name, ok_action := json_item.action.(string)
		if !ok_button || !ok_action do return {}, false
		if action_name != "press" && action_name != "release" do return {}, false
		parsed_event.payload = MouseButtonPayload{button = button_code, press = action_name == "press"}
	case .TeleportTo, .LookAt:
		target_field := json_item.position
		if event_type == .LookAt do target_field = json_item.target
		vector_values, ok_vector := target_field.([]f64)
		if !ok_vector || len(vector_values) != 3 do return {}, false
		parsed_event.payload = Vec3fPayload{v = {f32(vector_values[0]), f32(vector_values[1]), f32(vector_values[2])}}
	case .AddBlock, .RemoveBlock:
		position_values, ok_position := json_item.position.([]f64)
		if !ok_position || len(position_values) != 3 do return {}, false
		resolved_block_id := u32(0)
		if event_type == .AddBlock {
			block_id_raw, has_block_id := json_item.block_id.(u32)
			if !has_block_id || block_id_raw == 0 || block_id_raw > 65535 do return {}, false
			resolved_block_id = u32(block_id_raw)
		}
		parsed_event.payload = Vec3iPayload{
			v        = {i32(position_values[0]), i32(position_values[1]), i32(position_values[2])},
			block_id = resolved_block_id,
		}
	case .Wait:
		wait_seconds, ok_seconds := json_item.seconds.(f64)
		if !ok_seconds || wait_seconds < 0 do return {}, false
		parsed_event.payload = WaitPayload{seconds = wait_seconds}
	case .CloseRequested, .ToggleTelemetry, .TelemetrySnapshot:
		parsed_event.payload = struct {}{}
	}
	return parsed_event, true
}

@(private)
events_load_replay :: proc(replay_file_path: string) {
	file_data, read_error := os.read_entire_file_from_path(replay_file_path, context.allocator)
	if read_error != nil {
		log.errorf("Arquivo de replay não encontrado ou ilegível: {}", replay_file_path)
		os.exit(1)
	}

	lines := strings.split(string(file_data), "\n")
	parsed_list := make([dynamic]Event, 0, 512, context.temp_allocator)
	first_content_line := true
	for raw_line in lines {
		line := strings.trim_right(strings.trim_space(raw_line), "\r")
		if line == "" do continue

		parsed_event, valid := events_parse_line(line)
		if !valid {
			if first_content_line {
				log.errorf("Replay {}: JSON inválido na primeira linha; abortando", replay_file_path)
				os.exit(1)
			}
			events_state.replay_skipped += 1
			log.warnf("Replay: linha inválida ou tipo desconhecido, pulando: {}", line)
			continue
		}
		first_content_line = false
		append(&parsed_list, parsed_event)
	}
	delete(lines)

	events_state.replay_events = make([]Event, len(parsed_list), context.allocator)
	copy(events_state.replay_events, parsed_list[:])
	for i := 1; i < len(events_state.replay_events); i += 1 {
		for j := i; j > 0 && events_state.replay_events[j].t < events_state.replay_events[j - 1].t; j -= 1 {
			events_state.replay_events[j], events_state.replay_events[j - 1] = events_state.replay_events[j - 1], events_state.replay_events[j]
		}
	}

	log.infof(
		"Replay carregado: {} eventos, {} linhas puladas ({})",
		len(events_state.replay_events),
		events_state.replay_skipped,
		replay_file_path,
	)
}

@(private)
events_key_name :: proc(key: i32, scancode: i32) -> string {
	name := glfw.GetKeyName(key, scancode)
	if name == "" do return "?"
	return string(name)
}

@(private)
events_now :: proc "contextless" () -> f64 {
	return glfw.GetTime() - events_state.start_time_seconds
}

@(private)
events_push :: proc "contextless" (event: Event) {
	next_tail_index := (events_state.tail_index + 1) % EVENT_QUEUE_CAPACITY
	if next_tail_index == events_state.head_index {
		events_state.overflow_count += 1
		return
	}
	events_state.queue[events_state.tail_index] = event
	events_state.tail_index = next_tail_index
}

@(private)
events_record_line :: proc(event: Event) {
	if events_state.record_file == nil do return
	output_line: string
	switch payload in event.payload {
	case KeyPayload:
		key_name := events_key_name(payload.key, payload.scancode)
		if payload.duration >= 0 {
			output_line = fmt.tprintf(
				`{{"t": {}, "type": "KeyPress", "key": {}, "key_name": "{}", "duration": {}}}` + "\n",
				fmt.tprintf("%.6f", event.t),
				payload.key,
				key_name,
				fmt.tprintf("%.3f", payload.duration),
			)
		} else {
			output_line = fmt.tprintf(
				`{{"t": {}, "type": "{}", "key": {}, "key_name": "{}"}}` + "\n",
				fmt.tprintf("%.6f", event.t),
				event_type_name(event.type),
				payload.key,
				key_name,
			)
		}
	case MouseMovePayload:
		output_line = fmt.tprintf(
			`{{"t": {}, "type": "MouseMove", "dx": {}, "dy": {}}}` + "\n",
			fmt.tprintf("%.6f", event.t),
			fmt.tprintf("%.4f", payload.dx),
			fmt.tprintf("%.4f", payload.dy),
		)
	case MouseButtonPayload:
		action_name := payload.press ? "press" : "release"
		output_line = fmt.tprintf(
			`{{"t": {}, "type": "MouseButton", "button": {}, "action": "{}"}}` + "\n",
			fmt.tprintf("%.6f", event.t),
			payload.button,
			action_name,
		)
	case Vec3fPayload:
		field_name := event.type == .TeleportTo ? "position" : "target"
		output_line = fmt.tprintf(
			`{{"t": {}, "type": "{}", "{}": [{}, {}, {}]}}` + "\n",
			fmt.tprintf("%.6f", event.t),
			event_type_name(event.type),
			field_name,
			fmt.tprintf("%.4f", payload.v.x),
			fmt.tprintf("%.4f", payload.v.y),
			fmt.tprintf("%.4f", payload.v.z),
		)
	case Vec3iPayload:
		if event.type == .AddBlock {
			output_line = fmt.tprintf(
				`{{"t": {}, "type": "AddBlock", "position": [{}, {}, {}], "block_id": {}}}` + "\n",
				fmt.tprintf("%.6f", event.t),
				payload.v.x,
				payload.v.y,
				payload.v.z,
				payload.block_id,
			)
		} else {
			output_line = fmt.tprintf(
				`{{"t": {}, "type": "RemoveBlock", "position": [{}, {}, {}]}}` + "\n",
				fmt.tprintf("%.6f", event.t),
				payload.v.x,
				payload.v.y,
				payload.v.z,
			)
		}
	case WaitPayload:
		output_line = fmt.tprintf(
			`{{"t": {}, "type": "Wait", "seconds": {}}}` + "\n",
			fmt.tprintf("%.6f", event.t),
			fmt.tprintf("%.3f", payload.seconds),
		)
	case struct {}:
		output_line = fmt.tprintf(
			`{{"t": {}, "type": "{}"}}` + "\n",
			fmt.tprintf("%.6f", event.t),
			event_type_name(event.type),
		)
	}
	strings.write_string(&events_state.record_buffer, output_line)
}

@(private="file")
events_flush_buffer :: proc(force_disk_flush: bool) {
	if events_state.record_file == nil do return
	buffered := strings.to_string(events_state.record_buffer)
	if len(buffered) > 0 {
		os.write_string(events_state.record_file, buffered)
		strings.builder_reset(&events_state.record_buffer)
	}
	if force_disk_flush {
		os.flush(events_state.record_file)
	}
	events_state.last_record_flush = time.tick_now()
}

@(private)
events_recorder_open :: proc() {
	target_path := events_state.record_path
	if target_path == "" {
		if !os.is_dir(events_output_directory) {
			os.make_directory(events_output_directory)
		}
		target_path = fmt.tprintf("%s/events_%s.jsonl", events_output_directory, events_timestamp_string())
	}
	opened_file := events_try_open(target_path)
	if opened_file == nil {
		log.errorf("Falha ao abrir arquivo de eventos {}", target_path)
		events_state.record_enabled = false
		return
	}
	events_state.record_file = opened_file
	events_state.record_path = target_path
	log.infof("Gravação de eventos em {}", target_path)
}

@(private)
events_timestamp_string :: proc() -> string {
	now := time.now()
	year, month, day := time.date(now)
	hour, minute, second := time.clock(now)
	return fmt.tprintf("%04d%02d%02d_%02d%02d%02d", year, int(month), day, hour, minute, second)
}

@(private)
events_try_open :: proc(file_path: string) -> ^os.File {
	for character_index := 0; character_index < len(file_path); character_index += 1 {
		if file_path[character_index] == '/' {
			os.make_directory(file_path[:character_index])
		}
	}
	opened_file, open_error := os.open(file_path, os.O_WRONLY | os.O_CREATE | os.O_TRUNC)
	if open_error == nil do return opened_file
	return nil
}

@(private)
event_type_from_name :: proc(type_name: string) -> (EventType, bool) {
	switch type_name {
	case "KeyPress":
		return .KeyPress, true
	case "KeyRelease":
		return .KeyRelease, true
	case "MouseMove":
		return .MouseMove, true
	case "MouseButton":
		return .MouseButton, true
	case "CloseRequested":
		return .CloseRequested, true
	case "TeleportTo":
		return .TeleportTo, true
	case "LookAt":
		return .LookAt, true
	case "AddBlock":
		return .AddBlock, true
	case "RemoveBlock":
		return .RemoveBlock, true
	case "Wait":
		return .Wait, true
	case "ToggleTelemetry":
		return .ToggleTelemetry, true
	case "TelemetrySnapshot":
		return .TelemetrySnapshot, true
	}
	return {}, false
}

@(private)
event_type_name :: proc(event_type: EventType) -> string {
	switch event_type {
	case .KeyPress:
		return "KeyPress"
	case .KeyRelease:
		return "KeyRelease"
	case .MouseMove:
		return "MouseMove"
	case .MouseButton:
		return "MouseButton"
	case .CloseRequested:
		return "CloseRequested"
	case .TeleportTo:
		return "TeleportTo"
	case .LookAt:
		return "LookAt"
	case .AddBlock:
		return "AddBlock"
	case .RemoveBlock:
		return "RemoveBlock"
	case .Wait:
		return "Wait"
	case .ToggleTelemetry:
		return "ToggleTelemetry"
	case .TelemetrySnapshot:
		return "TelemetrySnapshot"
	}
	return "?"
}
