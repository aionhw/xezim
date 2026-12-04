`ifndef SVTEST_DEFS_SVH
`define SVTEST_DEFS_SVH

`define SVTEST_INIT \
  int failures = 0;

`define SVTEST_CHECK(expr, msg) \
  if (!(expr)) begin \
    failures++; \
    $display("FAIL: %s", msg); \
  end

`define SVTEST_PASSFAIL \
  if (failures == 0) begin \
    $display("TEST_PASS"); \
  end else begin \
    $display("TEST_FAIL count=%0d", failures); \
    $fatal(1); \
  end

`endif

// -----------------------------------------------------------------------------
// Bug: xezim's type lint (src/type_lint.rs) rejects LEGAL IEEE 1800-2017
// §6.19.3 assignments whenever the RHS is an element of a packed array of
// enums, because resolve_packed_dims_on_ref() (~724) and index_ty() (~1974)
// erase the element's enum identity down to a plain logic vector.  The lint
// then reports "cannot assign logic vector to ... of type enum ... §6.19.3".
// -----------------------------------------------------------------------------

package parlor_pkg;
  typedef enum logic [1:0] {
    VANILLA    = 2'b00,
    CHOCOLATE  = 2'b01,
    STRAWBERRY = 2'b10,
    PISTACHIO  = 2'b11
  } flavor_t;
  typedef flavor_t [3:0] sampler_t;               // typedef'd packed flavor array
  typedef struct packed {
    bit      sprinkles;
    flavor_t scoop;                               // struct member of enum type
  } order_t;
  typedef struct packed {
    flavor_t [3:0] tub;                           // struct member that is a
  } freezer_t;                                    // packed enum array
endpackage

module comprehensive_mwe;
  import parlor_pkg::*;

  `SVTEST_INIT

  // c12: module-scope variable declaration initializer (board_c12 is
  // initialized first; declaration order guarantees the read sees [1]).
  // NOTE: concatenation is MSB-first, so the RIGHTMOST literal lands in [0].
  flavor_t [3:0] flavor_board_c12 = {PISTACHIO, CHOCOLATE, STRAWBERRY, VANILLA};
  flavor_t       craving_c12      = flavor_board_c12[1];   // STRAWBERRY

  // c13: continuous assignment from a packed enum array element
  flavor_t [3:0] flavor_board_c13 = {CHOCOLATE, STRAWBERRY, VANILLA, PISTACHIO};
  flavor_t       craving_c13;
  assign craving_c13 = flavor_board_c13[0];                // PISTACHIO

  // c14: function whose FORMAL is a packed enum array; element read inside
  function void scoop_from(flavor_t [3:0] board, output flavor_t chosen);
    chosen = board[2];
  endfunction

  // c08: function taking an enum formal, called with an array element
  function flavor_t taste_test(flavor_t single);
    return single;
  endfunction

  // c09/c10: function return-value variable / return statement from element
  function flavor_t chef_pick();
    flavor_t [3:0] kitchen_board;
    kitchen_board[0] = VANILLA;
    chef_pick = kitchen_board[0];       // return-value variable assignment
  endfunction
  function flavor_t chef_return();
    flavor_t [3:0] kitchen_board;
    kitchen_board[1] = CHOCOLATE;
    return kitchen_board[1];            // return statement
  endfunction

  // p00: PRIMARY REPRO - struct typedef scoped INSIDE the class, packed enum
  // array is a TASK-LOCAL variable, and the element is selected with a
  // VARIABLE index (the exact shape of the reported production failure).
  class scoop_bot;
    typedef struct packed {
      bit          sprinkles;
      logic [1:0]  slot;
      flavor_t     scoop;
    } order_info_t;

    order_info_t today_order;

    task serve();
      flavor_t [3:0] flavor_board;
      flavor_board[0]     = CHOCOLATE;
      flavor_board[1]     = PISTACHIO;
      today_order.sprinkles = 1'b1;
      today_order.slot      = 2'd1;
      // vvv THE ONE-LINER THAT MELTED THE FREEZER vvv
      today_order.scoop = flavor_board[today_order.slot];
      // ^^^ legal: element of packed enum array -> enum member, same type ^^^
    endtask
  endclass

  // c15: class properties (closest cousin to p00, but with a package-scope
  // struct type and a constant index)
  class parlor_bot;
    flavor_t [3:0] flavor_board;
    order_t        order_card;
    task stock_and_serve();
      flavor_board[3]  = PISTACHIO;
      order_card.scoop = flavor_board[3];
    endtask
  endclass

  // ---------------- primary + false-positive cousins ----------------

  initial begin : p00_primary_repro
    static scoop_bot bot = new();
    bot.serve();
    `SVTEST_CHECK(bot.today_order.sprinkles == 1'b1, "p00: scoop_bot forgot the sprinkles")
    `SVTEST_CHECK(bot.today_order.slot == 2'd1, "p00: scoop_bot aimed at the wrong slot")
    `SVTEST_CHECK(bot.today_order.scoop == PISTACHIO, "p00: scoop_bot flung the wrong scoop")
  end

  initial begin : c01_elem_to_struct_member
    flavor_t [3:0] flavor_board;
    order_t order_card;
    flavor_board[0] = VANILLA;
    order_card.scoop = flavor_board[0];     // canonical form of the bug
    `SVTEST_CHECK(order_card.scoop == VANILLA, "c01: order card came back scoopless")
  end

  initial begin : c02_elem_to_enum_var
    flavor_t [3:0] flavor_board;
    flavor_t craving;
    flavor_board[0] = VANILLA;
    craving          = flavor_board[0];     // blocking assign to plain enum var
    `SVTEST_CHECK(craving == VANILLA, "c02: craving left unsatisfied")
  end

  initial begin : c03_elem_nonblocking
    flavor_t [3:0] flavor_board;
    flavor_t craving;
    flavor_board[2] = STRAWBERRY;
    craving        <= flavor_board[2];      // nonblocking assign
    #1;
    `SVTEST_CHECK(craving == STRAWBERRY, "c03: nonblocking craving never landed")
  end

  initial begin : c04_elem_ternary
    flavor_t [3:0] flavor_board;
    flavor_t craving;
    bit indecisive;
    flavor_board[0] = VANILLA;
    flavor_board[1] = PISTACHIO;
    indecisive      = 1'b1;
    craving         = indecisive ? flavor_board[0] : flavor_board[1];
    `SVTEST_CHECK(craving == VANILLA, "c04: indecisive ternary chose poorly")
  end

  initial begin : c05_multidim_packed_elem
    flavor_t [3:0][1:0] flavor_wall;
    flavor_t craving;
    flavor_wall[1][0] = CHOCOLATE;
    craving           = flavor_wall[1][0];  // multi-dimensional packed element
    `SVTEST_CHECK(craving == CHOCOLATE, "c05: flavor wall crumbled")
  end

  initial begin : c06_typedefd_packed_arr_elem
    sampler_t flight;                       // typedef'd packed enum array
    flavor_t craving;
    flight[0] = VANILLA;
    craving   = flight[0];
    `SVTEST_CHECK(craving == VANILLA, "c06: sampler flight grounded")
  end

  initial begin : c07_struct_member_packed_arr_elem
    freezer_t f;                             // struct member is a packed array
    flavor_t craving;
    f.tub[0] = VANILLA;
    craving  = f.tub[0];
    `SVTEST_CHECK(craving == VANILLA, "c07: freezer tub misplaced")
  end

  initial begin : c08_elem_as_func_actual
    flavor_t [3:0] flavor_board;
    flavor_board[3] = PISTACHIO;
    `SVTEST_CHECK(taste_test(flavor_board[3]) == PISTACHIO, "c08: taste test spat out the wrong flavor")
  end

  initial begin : c09_func_retvar_from_elem
    `SVTEST_CHECK(chef_pick() == VANILLA, "c09: chef picked soup. again.")
  end

  initial begin : c10_func_return_stmt
    `SVTEST_CHECK(chef_return() == CHOCOLATE, "c10: chef returned empty-handed")
  end

  initial begin : c11_for_init_decl
    flavor_t [3:0] flavor_board;
    flavor_board[0] = VANILLA;
    for (flavor_t craving = flavor_board[0]; craving == VANILLA; craving = CHOCOLATE) begin
      `SVTEST_CHECK(craving == VANILLA, "c11: for-loop craving never initialized")
      break;
    end
  end

  initial begin : c12_module_scope_decl_init
    `SVTEST_CHECK(craving_c12 == STRAWBERRY, "c12: module-scope craving initialized to despair")
  end

  initial begin : c13_continuous_assign
    #1;                                  // let the continuous assignment settle
    `SVTEST_CHECK(craving_c13 == PISTACHIO, "c13: continuous assign, continuously wrong")
  end

  initial begin : c14_func_formal_packed_enum_arr
    flavor_t [3:0] flavor_board;
    flavor_t chosen;
    flavor_board[2] = STRAWBERRY;
    scoop_from(flavor_board, chosen);    // formal is a packed enum array
    `SVTEST_CHECK(chosen == STRAWBERRY, "c14: scoop_from scooped the wrong board")
  end

  initial begin : c15_class_property_task
    static parlor_bot p = new();
    p.stock_and_serve();
    `SVTEST_CHECK(p.order_card.scoop == PISTACHIO, "c15: parlor_bot had a meltdown")
  end

  initial begin : c16_pkg_imported_enum
    // The whole file imports flavor_t from parlor_pkg (as the originating
    // design does); this case makes that aspect explicit with module-scope
    // aggregates.
    flavor_t [3:0] flavor_board;
    order_t order_card;
    flavor_board[0]  = VANILLA;
    order_card.scoop = flavor_board[0];
    `SVTEST_CHECK(order_card.scoop == VANILLA, "c16: package flavor lost in transit")
  end

  // ---------------- legal controls (pass today; must keep passing) ---------

  initial begin : k01_unpacked_elem_to_enum_var
    flavor_t pantry[4];                  // fixed-size UNPACKED array of enums
    flavor_t craving;
    pantry[0] = VANILLA;
    craving   = pantry[0];               // element type kept via Ty::Unpacked
    `SVTEST_CHECK(craving == VANILLA, "k01: pantry (unpacked) elem")
  end

  initial begin : k02_queue_elem_to_enum_var
    flavor_t waiting_line[$];
    flavor_t craving;
    waiting_line.push_back(CHOCOLATE);
    craving = waiting_line[0];
    `SVTEST_CHECK(craving == CHOCOLATE, "k02: waiting line (queue) elem")
  end

  initial begin : k03_dyn_elem_to_enum_var
    flavor_t grab_bag[];
    flavor_t craving;
    grab_bag  = new[2];
    grab_bag[0] = STRAWBERRY;
    craving   = grab_bag[0];
    `SVTEST_CHECK(craving == STRAWBERRY, "k03: grab bag (dynamic) elem")
  end

  initial begin : k04_assoc_elem_to_enum_var
    flavor_t secret_menu[int];
    flavor_t craving;
    secret_menu[5] = PISTACHIO;
    craving        = secret_menu[5];
    `SVTEST_CHECK(craving == PISTACHIO, "k04: secret menu (associative) elem")
  end

  initial begin : k05_elem_to_elem
    flavor_t [3:0] flavor_board;
    flavor_board[0] = VANILLA;
    flavor_board[1] = flavor_board[0];   // packed elem -> packed elem
    `SVTEST_CHECK(flavor_board[1] == VANILLA, "k05: board-to-board transfer")
  end

  initial begin : k06_explicit_cast
    flavor_t [3:0] flavor_board;
    flavor_t craving;
    flavor_board[0] = VANILLA;
    craving = flavor_t'(flavor_board[0]);  // explicit cast: always allowed
    `SVTEST_CHECK(craving == VANILLA, "k06: explicit cast")
  end

  initial begin : k07_case_and_compare
    flavor_t [3:0] flavor_board;
    int verdict;
    flavor_board[0] = VANILLA;
    if (flavor_board[0] == VANILLA) verdict = 1;  // comparisons unrestricted
    case (flavor_board[0])
      VANILLA:  verdict = 2;
      default:  verdict = 3;
    endcase
    `SVTEST_CHECK(verdict == 2, "k07: case/compare on elem")
  end

  initial begin : k08_paren_elem
    flavor_t [3:0] flavor_board;
    flavor_t craving;
    flavor_board[0] = VANILLA;
    craving = (flavor_board[0]);         // parenthesized element read
    `SVTEST_CHECK(craving == VANILLA, "k08: parenthesized craving")
  end

  initial begin : k09_struct_member_to_elem
    // The WRITE direction (legal, and legal in the originating design too):
    // an enum struct member stored into a packed enum array element.
    flavor_t [3:0] flavor_board;
    order_t order_card;
    order_card.scoop = CHOCOLATE;
    flavor_board[2]  = order_card.scoop;
    `SVTEST_CHECK(flavor_board[2] == CHOCOLATE, "k09: struct member -> elem (write dir)")
  end

  initial begin : k10_assign_pattern_member
    flavor_t [3:0] flavor_board;
    order_t order_card;
    flavor_board[0] = VANILLA;
    order_card = '{sprinkles: 1'b1, scoop: flavor_board[0]};
    `SVTEST_CHECK(order_card.sprinkles == 1'b1 && order_card.scoop == VANILLA, "k10: assignment pattern member")
  end

  initial begin : k11_packed_struct_arr_elem_to_struct
    order_t [3:0] ticket_stack;          // packed array of packed structs
    order_t order_card;
    ticket_stack[0].sprinkles = 1'b1;
    ticket_stack[0].scoop     = VANILLA;
    order_card = ticket_stack[0];        // whole struct element copy
    `SVTEST_CHECK(order_card.sprinkles == 1'b1 && order_card.scoop == VANILLA, "k11: ticket stack copy")
  end

  initial begin : k12_packed_struct_arr_elem_member
    order_t [3:0] ticket_stack;
    flavor_t craving;
    ticket_stack[0].scoop = VANILLA;
    craving = ticket_stack[0].scoop;     // enum member of struct array element
    `SVTEST_CHECK(craving == VANILLA, "k12: ticket member read")
  end

  initial begin : summary
    #2;
    `SVTEST_PASSFAIL
    $finish;
  end
endmodule

