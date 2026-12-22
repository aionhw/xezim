// Baseline semantics for class reclamation: every retained handle must survive
// allocation churn, including handles that are not ordinary scalar globals.
#[test]
fn retained_class_handles_survive_allocation_churn() {
    let sim = crate::simulate(
        include_str!("../../../tests/fixtures/memory/heap_lifetimes.sv"),
        100_000,
    )
    .expect("heap lifetime fixture");
    assert!(sim.finished);
    assert_eq!(sim.error_count, 0);
    assert!(sim
        .output
        .iter()
        .any(|line| { line.message.contains("HEAP_LIFETIMES_PASS checks=5") }));
}

#[test]
fn lifetime_fixture_exercises_hidden_roots_while_processes_are_parked() {
    let sim = crate::simulate(
        include_str!("../../../tests/fixtures/memory/heap_lifetimes.sv"),
        8,
    )
    .expect("parked heap lifetime fixture");
    assert!(!sim.finished);
    assert_eq!(sim.error_count, 0);
    let node = |id| {
        sim.heap
            .iter()
            .enumerate()
            .find_map(|(handle, object)| {
                let object = object.as_ref()?;
                (object.class_name == "Node"
                    && object.read_prop("id").and_then(|v| v.to_u64()) == Some(id))
                .then_some(handle as u64)
            })
            .expect("retained node")
    };
    // These values are captured outside the ordinary current local frame.
    let blocked = node(66);
    assert!(sim
        .mailbox_put_waiters
        .values()
        .flatten()
        .any(|waiter| { waiter.value.to_u64() == Some(blocked) }));
    let mut trace = super::heap_trace::HandleTrace::new(sim.heap.len());
    trace.trace(&sim.process_contexts).unwrap();
    let shadowed = node(99);
    assert!(
        trace.candidates.get(shadowed as usize),
        "serialized context omitted shadowed handle"
    );
    assert!(sim.process_contexts.values().any(|ctx| {
        ctx.block_scope_saves.iter().any(|scope| {
            scope
                .shadowed
                .iter()
                .any(|(_, value)| value.to_u64() == Some(shadowed))
        })
    }));
}

#[test]
fn heap_graph_keeps_hidden_roots_and_drops_unreferenced_churn() {
    let sim = crate::simulate(
        include_str!("../../../tests/fixtures/memory/heap_lifetimes.sv"),
        8,
    )
    .expect("parked class graph");
    let marked = sim
        .class_heap_reachability_probe()
        .expect("trace class graph");
    for id in [11, 22, 23, 33, 44, 55, 66, 71, 77, 99] {
        let handle = sim
            .heap
            .iter()
            .position(|object| {
                object.as_ref().is_some_and(|o| {
                    o.class_name == "Node"
                        && o.read_prop("id").and_then(|v| v.to_u64()) == Some(id)
                })
            })
            .expect("retained node");
        assert!(marked[handle], "live node {id} was omitted from the graph");
    }
    let allocated = sim.heap.iter().filter(|o| o.is_some()).count();
    let reachable = marked.iter().filter(|&&b| b).count();
    assert!(
        reachable < allocated / 2,
        "graph retained all churn: {reachable}/{allocated}"
    );
}

/// §8.7: sweeping an object releases its signal values and metadata, even
/// for collections that have a declaration but no stored elements.
#[test]
fn class_sweep_removes_owned_storage_and_preserves_other_instances() {
    let mut sim = crate::simulate(
        r#"
        class Storage;
          int id;
          bit [127:0] fixed_data[4];
          int queue_data[$];
          int assoc_data[int];
          int empty_assoc[string];
          function new(int n);
            id = n;
            fixed_data[0] = 128'h123456789abcdef0123456789abcdef0;
            queue_data.push_back(n);
            assoc_data[7] = n;
          endfunction
        endclass
        module top;
          Storage retained, temporary;
          initial begin
            retained = new(42);
            temporary = new(43);
            temporary = null;
            $finish;
          end
        endmodule
    "#,
        100,
    )
    .expect("owned storage fixture");
    let owner = |id| {
        sim.heap
            .iter()
            .position(|o| {
                o.as_ref().is_some_and(|o| {
                    o.class_name == "Storage"
                        && o.read_prop("id").and_then(|v| v.to_u64()) == Some(id)
                })
            })
            .unwrap()
    };
    let live = owner(42);
    let dead = owner(43);
    let dead_array = format!("{dead}#fixed_data");
    let live_array = format!("{live}#fixed_data");
    let dead_assoc = format!("{dead}#empty_assoc");
    let live_assoc = format!("{live}#empty_assoc");
    let dead_assoc_data = format!("{dead}#assoc_data");
    let live_assoc_data = format!("{live}#assoc_data");
    let dead_queue = format!("{dead}#queue_data");
    let live_queue = format!("{live}#queue_data");
    // Slotted class associative arrays and 1-D queues stay off the global
    // `module.*` and `signals` maps; they live in `ClassInstance::collections`.
    assert!(!sim.module.associative_arrays.contains_key(&dead_assoc));
    assert!(!sim.module.associative_arrays.contains_key(&live_assoc));
    assert!(!sim.module.queue_vars.contains(&dead_queue));
    assert!(!sim.module.dynamic_arrays.contains(&dead_queue));
    assert!(!sim.module.arrays.contains_key(&dead_queue));
    assert!(!sim.signals.contains_key(&format!("{dead_queue}.size")));
    assert_eq!(sim.get_queue_size(&dead_queue), 1);
    assert_eq!(sim.get_queue_size(&live_queue), 1);
    assert_eq!(
        sim.sig_get(&format!("{dead_queue}[0]")).and_then(|v| v.to_u64()),
        Some(43)
    );
    assert_eq!(
        sim.sig_get(&format!("{live_queue}[0]")).and_then(|v| v.to_u64()),
        Some(42)
    );
    assert!(sim.has_assoc_entry(&dead_assoc));
    assert!(sim.has_assoc_entry(&live_assoc));
    assert_eq!(
        sim.assoc_get_by_canon(&dead_assoc_data, "7").and_then(|v| v.to_u64()),
        Some(43)
    );
    assert_eq!(
        sim.assoc_get_by_canon(&live_assoc_data, "7").and_then(|v| v.to_u64()),
        Some(42)
    );
    assert!(sim.signals.elem_keys(&dead_assoc).is_empty());
    assert!(sim.class_metadata_keys_are_current());

    let live_slot = (live, "event".to_owned());
    let dead_slot = (dead, "event".to_owned());
    sim.event_obj_ids.insert(live_slot.clone(), 101);
    sim.event_obj_ids.insert(dead_slot.clone(), 101);
    sim.event_obj_slots
        .insert(101, vec![live_slot.clone(), dead_slot.clone()]);
    assert!(sim.signals.elem_keys(&dead_array).is_empty());
    assert!(!sim.module.arrays.contains_key(&dead_array));
    assert!(sim.has_array_entry(&dead_array));
    assert!(!sim.sig_elem_keys(&dead_array).is_empty());
    let saved = sim
        .sig_get(&format!("{live_array}[0]"))
        .cloned()
        .unwrap();
    let mut mask = vec![false; sim.heap.len()];
    mask[dead] = true;
    let slots = sim.heap.len();
    assert_eq!(sim.release_unreachable_class_storage(&mask), 1);
    assert!(sim.heap[dead].is_none());
    assert!(sim.heap[live].is_some());
    assert_eq!(sim.heap.len(), slots);
    assert!(sim.signals.elem_keys(&dead_array).is_empty());
    assert!(sim.sig_elem_keys(&dead_array).is_empty());
    assert!(!sim.has_array_entry(&dead_array));
    assert!(!sim.has_assoc_entry(&dead_assoc));
    assert!(sim.has_assoc_entry(&live_assoc));
    assert_eq!(sim.assoc_get_by_canon(&dead_assoc_data, "7"), None);
    assert_eq!(
        sim.assoc_get_by_canon(&live_assoc_data, "7").and_then(|v| v.to_u64()),
        Some(42)
    );
    assert_eq!(sim.get_queue_size(&dead_queue), 0);
    assert_eq!(sim.get_queue_size(&live_queue), 1);
    assert_eq!(
        sim.sig_get(&format!("{live_queue}[0]")).and_then(|v| v.to_u64()),
        Some(42)
    );
    assert!(!sim.event_obj_ids.contains_key(&dead_slot));
    assert_eq!(sim.event_obj_ids.get(&live_slot), Some(&101));
    assert_eq!(sim.event_obj_slots[&101], [live_slot]);
    assert!(sim.class_metadata_keys_are_current());
    assert!(
        !sim.signals
            .keys()
            .any(|n| super::Simulator::class_storage_owner(&n) == Some(dead))
    );
    assert_eq!(sim.sig_get(&format!("{live_array}[0]")), Some(&saved));
    assert!(sim.has_array_entry(&live_array));
    assert_eq!(sim.release_unreachable_class_storage(&mask), 0);
}

#[test]
fn paused_lifetime_fixture_resumes_after_prototype_mark_and_sweep() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut sim = crate::simulate(
                include_str!("../../../tests/fixtures/memory/heap_lifetimes.sv"),
                8,
            )
            .expect("paused collection fixture");
            let marked = sim.class_heap_reachability_probe().expect("mark roots");
            let mut dead: Vec<_> = marked.into_iter().map(|mark| !mark).collect();
            dead[0] = false;
            let before = sim.heap.iter().filter(|o| o.is_some()).count();
            let released = sim.release_unreachable_class_storage(&dead);
            assert!(released > before / 2, "reclaimed only {released}/{before}");
            sim.max_time = 100_000;
            sim.event_loop(false);
            assert!(sim.finished);
            assert_eq!(sim.error_count, 0);
            assert!(sim
                .output
                .iter()
                .any(|o| o.message.contains("HEAP_LIFETIMES_PASS checks=5")));
        })
        .unwrap()
        .join()
        .unwrap();
}

// §8.7: with reclamation on (the default), objects no handle reaches are
// freed between time slots while a retained alias keeps its object and data.
#[test]
fn default_reclamation_bounds_live_objects_under_churn() {
    if super::heap_gc::class_gc_mode() == super::heap_gc::ClassGcMode::Off {
        return;
    }
    let sim = crate::simulate(
        r#"
        class Sample;
          int data[16];
          int q[$];
          function new(int n); foreach (data[i]) data[i] = n + i; q.push_back(n); endfunction
        endclass
        module top;
          Sample current, kept;
          initial begin
            for (int n = 0; n < 60000; n++) begin
              current = new(n);
              if (n == 17) kept = current;
              if (n % 100 == 0) #1;
            end
            if (kept.data[3] != 20 || kept.q[0] != 17 || current.data[0] != 59999)
              $fatal(1, "retained data lost");
            $display("CHURN_PASS");
            $finish;
          end
        endmodule
    "#,
        100_000,
    )
    .expect("churn fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.output.iter().any(|o| o.message.contains("CHURN_PASS")));
    assert!(sim.class_gc_runs > 0, "no collection ran");
    let live = sim.heap.iter().filter(|o| o.is_some()).count();
    assert!(live < 25_000, "{live} objects still live after 60000 allocations");
}

// §8.7 (#1054): the elements of a fixed array member are name-keyed values
// of their own, so objects far fewer than the allocation threshold can hold
// most of the store. Their growth triggers a collection too.
#[test]
fn array_payloads_trigger_reclamation_below_the_allocation_count() {
    if super::heap_gc::class_gc_mode() != super::heap_gc::ClassGcMode::On {
        return;
    }
    let sim = crate::simulate(
        r#"
        class Item;
          byte data[256];
        endclass
        module top;
          Item h, kept;
          initial begin
            for (int n = 0; n < 2048; n++) begin
              h = new();
              h.data[0] = 7;
              h.data[255] = n[6:0];
              if (n == 17) kept = h;
              h = null;
              if (n % 64 == 63) #1;
            end
            if (kept.data[0] != 7 || kept.data[255] != 17) $fatal(1, "retained data lost");
            $display("PAYLOAD_PASS");
            $finish;
          end
        endmodule
    "#,
        100_000,
    )
    .expect("payload fixture");
    assert_eq!(sim.error_count, 0);
    assert!(
        sim.output
            .iter()
            .any(|o| o.message.contains("PAYLOAD_PASS"))
    );
    assert!(sim.class_gc_runs > 0, "no collection ran");
    let live = sim.heap.iter().filter(|o| o.is_some()).count();
    assert!(
        live < 1024,
        "{live} objects still live after 2048 allocations"
    );
}

/// §8.7 / §15.4.3: a captured pattern, rather than its tagged token, owns
/// the object until a queued message is consumed.
#[test]
fn mailbox_pattern_objects_survive_collection_and_delivery() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut sim = crate::simulate(
                include_str!("../../../tests/fixtures/memory/mailbox_pattern_gc.sv"),
                1,
            )
            .expect("queued pattern fixture");
            assert_eq!(sim.error_count, 0);
            let handle = sim
                .heap
                .iter()
                .position(|o| {
                    o.as_ref().is_some_and(|o| {
                        o.class_name == "Node"
                            && o.read_prop("tag").and_then(|v| v.to_u64()) == Some(777)
                    })
                })
                .expect("queued object");
            let marked = sim
                .class_heap_reachability_probe()
                .expect("trace queued pattern");
            assert!(marked[handle], "pattern's class handle was not retained");
            let mut dead: Vec<_> = marked.into_iter().map(|m| !m).collect();
            dead[0] = false;
            let released = sim.release_unreachable_class_storage(&dead);
            assert!(
                released > 0 || sim.class_gc_runs > 0,
                "neither automatic nor explicit collection ran"
            );
            assert!(sim.heap[handle].is_some());
            sim.max_time = 10;
            sim.event_loop(false);
            assert!(sim.finished);
            assert_eq!(sim.error_count, 0);
            assert_eq!(
                sim.output
                    .iter()
                    .filter(|o| o.message == "T|peek|777|99")
                    .count(),
                2
            );
            assert!(sim.output.iter().any(|o| o.message == "T|pattern|777|99"));
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A dead mailbox releases captured syntax; a full live mailbox and a
/// producer parked on it keep both their patterns (§8.7 / §15.4.1).
#[test]
fn dead_mailboxes_release_patterns_but_parked_producers_keep_theirs() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut sim = crate::simulate(
                r#"
typedef struct { int a; int b; } pair_t;
module top;
 mailbox #(pair_t) live = new(1), dropped = new();
 initial begin
   dropped.put('{a:11,b:22}); dropped=null;
   live.put('{a:33,b:44});
   fork live.put('{a:55,b:66}); join_none
   #10; $finish;
 end
endmodule
"#,
                1,
            )
            .expect("pattern cleanup fixture");
            assert_eq!(sim.error_count, 0);
            assert_eq!(sim.mbx_patterns.len(), 3);
            assert_eq!(
                sim.mailbox_put_waiters
                    .values()
                    .map(|q| q.len())
                    .sum::<usize>(),
                1
            );
            let dead_mailbox = *sim
                .mailboxes
                .keys()
                .find(|h| sim.mailbox_bound.get(h).copied().unwrap_or(0) == 0)
                .expect("unreferenced mailbox");
            let mut dead = vec![false; sim.heap.len()];
            dead[dead_mailbox] = true;
            sim.release_unreachable_class_storage(&dead);
            assert!(!sim.mailboxes.contains_key(&dead_mailbox));
            assert_eq!(sim.mbx_patterns.len(), 2);
            for v in sim
                .mailboxes
                .values()
                .flatten()
                .chain(sim.mailbox_put_waiters.values().flatten().map(|w| &w.value))
            {
                assert!(sim.mbx_pattern_items(v).is_some());
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

// §8.7: collections after the first trace only the previous survivors and
// the objects allocated since. An object that survived (through an edge from
// another survivor) must still be reclaimed once that edge goes away, and an
// object allocated later and reachable only from a survivor must stay live.
#[test]
fn incremental_collection_tracks_survivors_across_runs() {
    let sim = crate::simulate(
        include_str!("../../../tests/fixtures/memory/heap_incremental.sv"),
        100_000,
    )
    .expect("incremental heap fixture");
    assert!(sim.finished);
    assert_eq!(sim.error_count, 0);
    assert!(sim.class_gc_runs >= 3, "only {} collections", sim.class_gc_runs);
    assert!(sim
        .output
        .iter()
        .any(|line| line.message.contains("GC_INCR sum=9 next_null=1")));
    let ids: Vec<u64> = sim
        .heap
        .iter()
        .flatten()
        .filter(|object| object.class_name == "Node")
        .filter_map(|object| object.read_prop("id").and_then(|v| v.to_u64()))
        .filter(|&id| id < 1000)
        .collect();
    assert_eq!(ids, vec![1, 8], "node 7 must be reclaimed, 1 and 8 kept");
}

/// §7.5.1, §7.10.2, §7.12.1, §8.7 (#1667): removed elements and
/// locator temporaries no longer keep their class handles reachable.
#[test]
fn sequence_shrinks_and_locator_temps_release_handles() {
    let source = r#"
class Item;
  int id = 9917;
endclass
module top;
  Item h, keep;
  Item pop_q[$], del_q[$], locator_q[$], da[];
  initial begin
    da = new[256];
    for (int i = 0; i < 256; i++) begin
      h = new;
      pop_q.push_back(h);
      del_q.push_back(h);
      locator_q.push_back(h);
      da[i] = h;
    end
    keep = h; h = null;
    if (locator_q.unique().size() != 256) $fatal(1, "locator size");
    $display("locator: %p", locator_q.find_first with (item != null));
    repeat (256) begin
      h = pop_q.pop_back(); h = null;
      h = locator_q.pop_front(); h = null;
    end
    del_q.delete();
    da = new[0](da);
    if (keep.id != 9917 || pop_q.size() != 0 || del_q.size() != 0 ||
        locator_q.size() != 0 || da.size() != 0) $fatal(1, "live handle or size");
    $finish;
  end
endmodule
"#;
    let sim = crate::simulate(source, 100).expect("collection fixture");
    assert_eq!(sim.error_count, 0);
    for name in ["pop_q", "del_q", "locator_q", "da"] {
        assert!(
            sim.signals.elem_keys(name).is_empty(),
            "stale {name} values"
        );
    }
    assert!(
        !sim.signals
            .keys()
            .any(|key| key.starts_with("@locator") || key.starts_with("__xz_locator"))
    );
    let marked = sim.class_heap_reachability_probe().expect("trace roots");
    let keep = sim.get_signal("keep").unwrap().to_u64().unwrap() as usize;
    assert!(marked[keep], "live handle was not traced");
    let reachable = marked.iter().filter(|&&mark| mark).count();
    assert!(reachable < 32, "{reachable} surviving handles");
}

/// §7.10, §8.7 (#1667): integer queue positions are not object references.
#[test]
fn dense_integer_queue_positions_do_not_keep_class_objects() {
    let source = r#"
class Item;
endclass
module top;
  int q[$];
  Item h;
  initial begin
    repeat (256) begin
      h = new;
      q.push_back(0);
    end
    h = null;
    if (q.size() != 256) $fatal(1, "queue size");
    $finish;
  end
endmodule
"#;
    let sim = crate::simulate(source, 100).expect("index fixture");
    assert_eq!(sim.error_count, 0);
    let marked = sim.class_heap_reachability_probe().expect("trace roots");
    let reachable = marked.iter().filter(|&&mark| mark).count();
    assert!(
        reachable < 32,
        "{reachable} handles retained by queue positions"
    );
}

/// §6.21, §7.8 (#1667): associative metadata has the local array's lifetime.
#[test]
fn local_collection_metadata_is_reclaimed_with_the_frame() {
    let source = r#"
module top;
  task automatic churn();
    int a[int] = '{default: 17};
    int rows[][int];
    a[3] = 4;
    rows = new[2];
    rows[1][3] = 4;
    if (a[0] != 17 || rows[1][3] != 4) $fatal(1, "local collection");
  endtask
  initial begin
    repeat (32) churn();
    $finish;
  end
endmodule
"#;
    let sim = crate::simulate(source, 100).expect("metadata fixture");
    assert_eq!(sim.error_count, 0);
    assert!(
        !sim.module
            .assoc_elem_widths
            .keys()
            .any(|k| k.starts_with('@'))
    );
    assert!(!sim.module.assoc_defaults.keys().any(|k| k.starts_with('@')));
}

/// §9.7, §15.4.1: killing a blocked bounded-mailbox producer releases
/// its captured pattern and keeps FIFO delivery for the surviving items.
#[test]
fn killed_producer_releases_its_parked_mailbox_pattern() {
    let mut sim = crate::simulate(
        r#"
typedef struct { int a; int b; } pair_t;
module top;
 mailbox #(pair_t) box = new(1);
 process producer;
 initial begin
   pair_t received;
   box.put('{a:11,b:22});
   fork
     begin producer=process::self(); box.put('{a:33,b:44}); end
     begin #10; end
   join_none
   #1;
   producer.kill();
   #1;
   box.get(received);
   if (received.a != 11 || box.num() != 0) $fatal(1, "cancelled put delivered");
   $finish;
 end
endmodule
"#,
        1,
    )
    .expect("cancelled producer fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.mailbox_put_waiters.is_empty());
    assert!(sim.mailbox_put_by_pid.is_empty());
    assert_eq!(sim.mbx_patterns.len(), 1);
    sim.max_time = 10;
    sim.event_loop(false);
    assert!(sim.finished);
    assert_eq!(sim.error_count, 0);
    assert!(sim.mbx_patterns.is_empty());
}

/// §6.21, §7.8: registrations with no element value share the lifetime of
/// the automatic declaration, including nested row and member metadata.
#[test]
fn private_collection_owner_drops_metadata_only_rows() {
    let mut sim = crate::simulate("module top; endmodule", 1).expect("fixture");
    let root = "@rows#10";
    let row = "@rows#10[4]";
    let member = "@rows#10[4].a";
    let other = "@rows#11[4]";
    class_metadata!(
        sim.module.assoc_key_type_names,
        insert(row.into(), "int".into())
    );
    class_metadata!(sim.module.associative_arrays, insert(member.into(), false));
    class_metadata!(sim.real_signals, insert(member.into()));
    class_metadata!(sim.module.associative_arrays, insert(other.into(), false));
    sim.widths.insert(member.into(), 64);
    sim.signals
        .insert(format!("{row}.size"), super::Value::from_u64(2, 32));
    sim.signals
        .insert(format!("{row}[0]"), super::Value::from_u64(5, 32));
    sim.cleanup_dyn_storage(root);
    assert!(!sim.module.assoc_key_type_names.contains_key(row));
    assert!(!sim.module.associative_arrays.contains_key(member));
    assert!(!sim.real_signals.contains(member));
    assert!(!sim.widths.contains_key(member));
    assert!(sim.signals.elem_keys(root).is_empty());
    assert!(sim.module.associative_arrays.contains_key(other));
    assert!(sim.class_metadata_keys_are_current());
}

/// §7.8.4–§7.8.5, §8.7: an integral key and value do not pin an
/// unrelated object. A live class key keeps its object reachable.
#[test]
fn heap_mark_distinguishes_integral_and_class_associative_keys() {
    let mut sim = crate::simulate(
        r#"
class Item;
endclass
module top;
  Item h;
  int integral_keys[int];
  int class_keys[Item];
  int count;
  Item queue[$];
  initial begin
    repeat (700) h = new;
    h = null;
    $finish;
  end
endmodule
"#,
        10,
    )
    .expect("associative root fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.heap[573].is_some());
    sim.signals
        .insert("integral_keys[573]".into(), super::Value::from_u64(574, 32));
    sim.signals
        .insert("class_keys[575]".into(), super::Value::zero(32));
    let count = *sim.signal_name_to_id.get("count").expect("count signal");
    sim.signal_table[count] = super::Value::from_u64(576, 32);
    sim.prev_val[count] = 577;
    sim.set_queue_size("queue", 578);
    // The outer selector remains integral even when a nested field's
    // selector has no available type metadata.
    sim.signals.insert(
        "integral_keys[579].member[580]".into(),
        super::Value::zero(32),
    );
    let marked = sim.class_heap_reachability_probe().expect("trace keys");
    assert!(
        !marked[573],
        "integral key retained an unrelated class object"
    );
    assert!(
        !marked[574],
        "integral element retained an unrelated class object"
    );
    assert!(marked[575], "a class key lost its object");
    assert!(!marked[579], "an outer integral key retained an object");
    assert!(marked[580], "an unresolved nested key lost its candidate");
    assert!(
        !marked[578],
        "queue length retained an unrelated class object"
    );
    assert!(
        !marked[576] && !marked[577],
        "current or previous integer signal retained an unrelated class object"
    );
}

/// §7.9.2, §8.7: deleting an associative entry drops its runtime rows,
/// including metadata-only rows that would otherwise retain handles.
#[test]
fn associative_delete_releases_owned_rows_without_touching_siblings() {
    use crate::ast::{
        Span,
        expr::{ExprKind, Expression, NumberBase, NumberLiteral},
    };

    let mut sim = crate::simulate("module top; endmodule", 1).expect("fixture");
    let array = "@rows#40";
    let deleted = "@rows#40[1]";
    let retained = "@rows#40[10]";
    class_metadata!(sim.module.associative_arrays, insert(array.into(), false));
    for row in [deleted, retained] {
        class_metadata!(sim.module.dynamic_arrays, insert(row.into()));
        class_metadata!(
            sim.class_assoc_defaults,
            insert(format!("{row}[3]"), super::Value::from_u64(17, 32))
        );
        sim.widths.insert(format!("{row}[9]"), 32);
        sim.signals
            .insert(format!("{row}.size"), super::Value::from_u64(1, 32));
        sim.signals
            .insert(format!("{row}[0]"), super::Value::from_u64(11, 32));
    }
    let index = Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: Some(32),
            signed: false,
            base: NumberBase::Decimal,
            value: "1".into(),
            cached_val: Default::default(),
        })),
        Span::dummy(),
    );
    assert!(sim.eval_builtin_method(array, "delete", &[index]).is_some());
    assert!(!sim.module.dynamic_arrays.contains(deleted));
    assert!(
        !sim.class_assoc_defaults
            .contains_key(&format!("{deleted}[3]"))
    );
    assert!(!sim.widths.contains_key(&format!("{deleted}[9]")));
    assert!(!sim.signals.contains_key(&format!("{deleted}[0]")));
    assert!(sim.module.dynamic_arrays.contains(retained));
    assert!(sim.signals.contains_key(&format!("{retained}[0]")));
    assert!(sim.eval_builtin_method(array, "delete", &[]).is_some());
    assert!(!sim.module.dynamic_arrays.contains(retained));
    assert!(sim.signals.elem_keys(array).is_empty());
    assert!(sim.module.associative_arrays.contains_key(array));
    assert!(sim.class_metadata_keys_are_current());
}

/// §7.8.4–§7.8.5, §8.25: the concrete key type of a parameterized class
/// determines whether the stored decimal key is an object edge.
#[test]
fn gc_uses_the_specialized_type_of_class_associative_keys() {
    let mut sim = crate::simulate(
        r#"
class Item; endclass
class Holder #(type Key = int);
  int entries[Key];
  Key values[$];
endclass
class Derived #(type Key = int) extends Holder #(Item);
endclass
module top;
  Holder #(int) integers;
  Derived #(int) handles;
  Item h;
  initial begin
    integers = new;
    handles = new;
    repeat (700) h = new;
    h = null;
    $finish;
  end
endmodule
"#,
        10,
    )
    .expect("specialized key fixture");
    assert_eq!(sim.error_count, 0);
    let owner = |name| sim.get_signal(name).unwrap().to_u64().unwrap();
    let integers = owner("integers");
    let handles = owner("handles");
    sim.signals
        .insert(format!("{integers}#entries[573]"), super::Value::zero(32));
    sim.signals
        .insert(format!("{handles}#entries[574]"), super::Value::zero(32));
    sim.set_queue_size(&format!("{integers}#values"), 1);
    sim.set_queue_size(&format!("{handles}#values"), 1);
    sim.signals.insert(
        format!("{integers}#values[0]"),
        super::Value::from_u64(575, 32),
    );
    sim.signals.insert(
        format!("{handles}#values[0]"),
        super::Value::from_u64(576, 64),
    );
    let marked = sim
        .class_heap_reachability_probe()
        .expect("trace keys and values");
    assert!(
        !marked[573],
        "an integral specialization retained an object"
    );
    assert!(marked[574], "a class specialization lost its key object");
    assert!(
        !marked[575],
        "an integral element specialization retained an object"
    );
    assert!(
        marked[576],
        "an inherited specialization lost its element object"
    );
}

/// §7.8, §8.7 (#1667): the key lookup of a call-local or object-owned
/// associative array leaves nothing behind once the call or object is gone.
#[test]
fn key_lookups_of_runtime_owned_arrays_are_not_memoized() {
    let source = r#"
class Holder;
  int a[int];
  function new(int n); a[n] = n; endfunction
  function int count(); return a.num(); endfunction
endclass
module top;
  int total;
  task automatic churn(int k);
    int la[int];
    string ls[string];
    Holder h = new(k);
    la[k] = k;
    ls["a"] = "b";
    total += la.num() + ls.num() + h.count();
    if (!la.exists(k) || la.first(k) != 1) $fatal(1, "local keys");
  endtask
  int fixed[int];
  initial begin
    fixed[3] = 1;
    for (int k = 0; k < 200; k++) churn(k);
    if (total != 600 || fixed.num() != 1) $fatal(1, "counts %0d", total);
    $display("KEYS_PASS");
    $finish;
  end
endmodule
"#;
    let sim = crate::simulate(source, 100).expect("key lookup fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.output.iter().any(|o| o.message.contains("KEYS_PASS")));
    let cache = sim.assoc_static_keys_cache.borrow();
    assert!(
        !cache
            .keys()
            .any(|prefix| super::heap_gc::StorageOwner::of(prefix).is_some()),
        "{:?}",
        cache.keys().take(4).collect::<Vec<_>>()
    );
    assert!(cache.len() < 8, "{} memoized prefixes", cache.len());
}

/// §18.12: `std::randomize(v)` looks for members named `v.<member>` to tell a
/// struct from a scalar. The signal names are fixed for the run, so each
/// prefix is looked up once instead of on every call.
#[test]
fn std_randomize_looks_up_member_names_once() {
    let source = r#"
module top;
  struct { int lo; int hi; } pair;
  int drawn = 0;
  initial begin
    for (int k = 0; k < 50; k++) begin
      automatic bit [31:0] v;
      if (!std::randomize(v)) $fatal(1, "scalar");
      if (!std::randomize(pair)) $fatal(1, "struct");
      if (v != 0 && pair.lo != 0 && pair.hi != 0 && pair.lo != pair.hi) drawn++;
    end
    if (drawn < 45) $fatal(1, "drawn %0d", drawn);
    $display("DRAW_PASS");
    $finish;
  end
endmodule
"#;
    let sim = crate::simulate(source, 100).expect("randomize fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.output.iter().any(|o| o.message.contains("DRAW_PASS")));
    let cache = sim.assoc_static_keys_cache.borrow();
    assert!(cache.get("v.").is_some_and(|keys| keys.is_empty()));
    assert_eq!(cache.get("pair.").map(|keys| keys.len()), Some(2));
}

/// §8.7 (#1667): the object table drops the pages whose objects were all
/// reclaimed instead of growing without bound. With the swept-handle
/// free-list (E.6-2) the table also bounds the high-water mark by recycling
/// a released handle, so a long churn run holds the peak LIVE count, not one
/// slot per object ever allocated.
#[test]
fn object_table_drops_pages_of_reclaimed_objects() {
    if super::heap_gc::class_gc_mode() == super::heap_gc::ClassGcMode::Off {
        return;
    }
    let sim = crate::simulate(
        r#"
        class Item; int v; function new(int n); v = n; endfunction endclass
        module top;
          Item current, kept;
          initial begin
            for (int n = 0; n < 120000; n++) begin
              current = new(n);
              if (n == 5000) kept = current;
              if (n % 100 == 0) #1;
            end
            if (kept.v != 5000 || current.v != 119999) $fatal(1, "retained object lost");
            $display("PAGES_PASS");
            $finish;
          end
        endmodule
    "#,
        100_000,
    )
    .expect("page fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.output.iter().any(|o| o.message.contains("PAGES_PASS")));
    assert!(sim.class_gc_runs > 1, "no collection ran");
    // §8.7 (#1667): with the swept-handle free-list (E.6-2) active, a released
    // handle is REUSED by the next `new()`, so `heap.len()` is the peak LIVE
    // watermark, not the count of objects ever allocated — the object table
    // must not grow with the run (120,000 objects were allocated here). It
    // must instead stay bounded well below that, while pages of all-empty
    // slots are dropped (checked below).
    assert!(
        sim.heap.len() < 120_000,
        "handles not reused: {} slots for 120000 allocations",
        sim.heap.len()
    );
    assert!(sim.heap.len() > 2, "no objects retained: {}", sim.heap.len());
    let pages = sim.heap.resident_pages();
    assert!(pages < 60, "{pages} pages resident for {} slots", sim.heap.len());
}

/// §4.4, §9.3.2 (#1667): a time step that wakes many processes does not
/// leave its event buffer behind in the wheel slot it used.
#[test]
fn busy_time_steps_do_not_keep_their_event_buffers() {
    let sim = crate::simulate(
        r#"
        module top;
          int sum;
          initial begin
            for (int t = 0; t < 40; t++) begin
              for (int k = 0; k < 300; k++)
                fork automatic int j = k; begin #1; sum += j & 1; end join_none
              #1;
            end
            #2;
            if (sum != 40 * 150) $fatal(1, "sum %0d", sum);
            $display("WHEEL_PASS");
            $finish;
          end
        endmodule
    "#,
        1000,
    )
    .expect("wheel fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.output.iter().any(|o| o.message.contains("WHEEL_PASS")));
    let largest = sim.event_queue.wheel.iter().map(|slot| slot.capacity()).max();
    assert!(largest.unwrap() <= 64, "slot capacity {largest:?}");
}

// §7.10.3: once an element of a queue of objects was bound to a `ref`
// formal, popping later elements must not keep their values (and the
// objects they hold) alive after the call has returned.
#[test]
fn queue_element_ref_does_not_retain_popped_objects() {
    if super::heap_gc::class_gc_mode() == super::heap_gc::ClassGcMode::Off {
        return;
    }
    let sim = crate::simulate(
        r#"
        class Obj; int v; int pad[16]; function new(int x); v = x; endfunction endclass
        module top;
          Obj q[$];
          task automatic touch(ref Obj o); o.v++; endtask
          initial begin
            Obj t;
            t = new(0); q.push_back(t);
            touch(q[0]);
            for (int i = 0; i < 40000; i++) begin
              t = new(i); q.push_back(t);
              t = q.pop_front();
              if (i % 100 == 0) #1;
            end
            if (q.size() != 1 || q[0].v != 39999) $fatal(1, "queue contents lost");
            $display("QREF_PASS");
            $finish;
          end
        endmodule
    "#,
        100_000,
    )
    .expect("queue ref churn");
    assert_eq!(sim.error_count, 0);
    assert!(sim.output.iter().any(|o| o.message.contains("QREF_PASS")));
    assert!(sim.detached_qref_vals.is_empty(), "detached values kept");
    assert!(sim.queue_elem_ids.is_empty(), "element ids still tracked");
    // Untouched `pad[16]` lives lazily in `ClassInstance::collections` with
    // zero allocation, so GC triggers on the 20k allocation cadence rather
    // than per-element signal growth; popped objects are still reclaimed well
    // below the 40k allocation count.
    let live = sim.heap.iter().filter(|o| o.is_some()).count();
    assert!(
        live < 25_000,
        "{live} objects still live after 40000 allocations"
    );
}

#[test]
fn class_and_local_collection_churn_leaves_no_owned_metadata_leaks() {
    let source = r#"
    typedef union tagged {
      int A;
      string B;
    } tu_t;
    typedef struct {
      int x;
      string s;
    } st_t;
    class Item;
      int v;
      function new(int n); v = n; endfunction
    endclass
    class Box;
      int q[$];
      int d[];
      int aa[string];
      int f2[2][3];
      int faa[2][string];
      int qq[$][$];
      int da2[][string];
      Item iq[$];
      Item iaa[string];
      st_t st_aa[string];
      st_t st_nd[2][2];
      tu_t u;
    endclass
    function automatic void bump(ref int x);
      x += 1;
    endfunction
    task automatic run_locals(int k);
      int lq[$];
      int ld[];
      int laa[string];
      int lqq[$][$];
      int lda[][string];
      int lfaa[2][string];
      tu_t lu;
      lq.push_back(k);
      bump(lq[0]);
      ld = new[2];
      ld[0] = k;
      laa["k"] = k;
      lqq.push_back('{k, k + 1});
      lda = new[1];
      lda[0]["a"] = k;
      lfaa[1]["b"] = k;
      lu = tagged B "local";
    endtask
    module top;
      initial begin
        Box h;
        Item tmp;
        for (int i = 0; i < 40; i++) begin
          h = new();
          h.q.push_back(i);
          bump(h.q[0]);
          h.d = new[2];
          h.d[0] = i;
          h.aa["k"] = i;
          h.f2[1][2] = i;
          h.faa[0]["a"] = i;
          h.qq.push_back('{i, i + 1});
          h.da2 = new[1];
          h.da2[0]["z"] = i;
          tmp = new(i);
          h.iq.push_back(tmp);
          h.iaa["item"] = new(i);
          h.st_aa["s"].x = i;
          h.st_aa["s"].s = "str";
          h.st_nd[0][1].x = i;
          h.st_nd[0][1].s = "nd";
          h.u = tagged B "class";
          run_locals(i);
          h = null;
          #1;
        end
        $display("OWNED_CLEAN_PASS");
        $finish;
      end
    endmodule
    "#;
    let mut sim = crate::simulate(source, 1000).expect("owned churn fixture");
    assert_eq!(sim.error_count, 0);
    assert!(sim.output.iter().any(|o| o.message.contains("OWNED_CLEAN_PASS")));
    let marked = sim.class_heap_reachability_probe().expect("mark roots");
    let mut dead: Vec<bool> = marked.into_iter().map(|m| !m).collect();
    dead[0] = false;
    let released = sim.release_unreachable_class_storage(&dead);
    let total_swept = sim.class_gc_released + released;
    assert!(total_swept > 50, "expected most objects swept, got {total_swept}");
    let live = sim.heap.iter().filter(|o| o.is_some()).count();
    assert!(live < 40, "expected bounded live objects, got {live}");
    // Verify no @local#id keys linger in any metadata table.
    let has_local = |k: &str| super::heap_gc::StorageOwner::of(k).is_some_and(|o| {
        matches!(o, super::heap_gc::StorageOwner::Local(_))
    });
    assert!(!sim.module.arrays.keys().any(|k| has_local(k)));
    assert!(!sim.module.arrays_2d.keys().any(|k| has_local(k)));
    assert!(!sim.module.arrays_nd.keys().any(|k| has_local(k)));
    assert!(!sim.module.dynamic_arrays.iter().any(|k| has_local(k)));
    assert!(!sim.module.queue_vars.iter().any(|k| has_local(k)));
    assert!(!sim.module.associative_arrays.keys().any(|k| has_local(k)));
    assert!(!sim.module.assoc_elem_widths.keys().any(|k| has_local(k)));
    assert!(!sim.module.assoc_index_widths.keys().any(|k| has_local(k)));
    assert!(!sim.module.var_decl_types.keys().any(|k| has_local(k)));
    assert!(!sim.assoc_tables.keys().any(|k| has_local(k)));
    assert!(!sim.local_coll_shapes.keys().any(|k| has_local(k)));
    assert!(!sim.local_coll_elems.keys().any(|k| has_local(k)));
    assert!(!sim.dynamic_assoc_dims.keys().any(|k| has_local(k)));
    assert!(!sim.queue_elem_ids.keys().any(|k| has_local(k)));
    assert!(!sim.active_union_tag.keys().any(|k| has_local(k)));
    assert!(!sim.tagged_union_strings.keys().any(|k| has_local(k)));
    assert!(!sim.string_signals.iter().any(|k| has_local(k)));
    // And verify any swept class handles have zero lingering metadata entries.
    let is_dead_class = |k: &str| {
        super::Simulator::class_storage_owner(k)
            .is_some_and(|h| sim.heap.get(h).and_then(Option::as_ref).is_none())
    };
    assert!(!sim.module.arrays.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.arrays_2d.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.arrays_nd.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.dynamic_arrays.iter().any(|k| is_dead_class(k)));
    assert!(!sim.module.queue_vars.iter().any(|k| is_dead_class(k)));
    assert!(!sim.module.associative_arrays.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.assoc_elem_widths.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.assoc_index_widths.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.var_decl_types.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.unpacked_decl_dims.keys().any(|k| is_dead_class(k)));
    assert!(!sim.module.descending_arrays.iter().any(|k| is_dead_class(k)));
    assert!(!sim.assoc_tables.keys().any(|k| is_dead_class(k)));
    assert!(!sim.queue_elem_ids.keys().any(|k| is_dead_class(k)));
    assert!(!sim.active_union_tag.keys().any(|k| is_dead_class(k)));
    assert!(!sim.tagged_union_strings.keys().any(|k| is_dead_class(k)));
    assert!(!sim.string_signals.iter().any(|k| is_dead_class(k)));
    assert!(sim.queue_elem_ids.is_empty(), "queue_elem_ids should be empty");
    assert!(!sim.active_union_tag.keys().any(|k| is_dead_class(k) || has_local(k)));
    assert!(!sim.tagged_union_strings.keys().any(|k| is_dead_class(k) || has_local(k)));
}
