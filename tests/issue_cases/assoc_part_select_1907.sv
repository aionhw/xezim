// ============================================================================
// The Great Associative-Array Biscuit Bake-Off
//
// One check module, one check macro, and a whole lot of silly names.
// An absent jar entry must be created when a slice of it is written.
// Local snack tins and class cookie jars sometimes share a name; the
// local one must win unless explicitly qualified.
//
// The empty interface is intentional: it keeps xezim's first-design-unit
// default-initialization behavior aligned with the original multi-module MWE.
// No checks live there.
//
// xrun: TEST_PASS
// xezim: FAIL lines for the same checks (the whole point of this MWE).
// ============================================================================

interface rubber_duck; endinterface

`define SVTEST_CHECK(condition, memo) \
  if (!(condition)) begin \
    oops_count++; \
    $display("FAIL: %s", memo); \
  end

module chuckle_mwe;

  int oops_count = 0;

  typedef bit [31:0] wombat_map_t [int];
  typedef logic [31:0] llama_map_t [int];
  typedef bit [31:0] sock_map_t [string];
  typedef bit [3:0][7:0] pancake_map_t [int];
  typedef bit [0:3][7:0] apple_map_t [int];
  typedef bit [7:4] noodle_map_t [int];
  typedef bit [31:0] snickerdoodle_map_t [bit [15:0]];
  typedef enum bit [1:0] {WAFFLE_RASPBERRY, WAFFLE_GOOSEBERRY, WAFFLE_BUBBLEGUM} crayon_t;
  typedef bit [31:0] crayon_map_t [crayon_t];
  typedef bit [31:0] giggle_biscuit_map_t [int];
  typedef logic [31:0] giggle_logic_llama_map_t [int];
  typedef bit [31:0] giggle_string_cheese_map_t [string];
  typedef bit [31:0] giggle_pancake_key_map_t [bit [15:0]];
  typedef enum bit [1:0] {GIGGLE_RASPBERRY, GIGGLE_GOOSEBERRY, GIGGLE_BUBBLEGUM} giggle_crayon_t;
  typedef bit [31:0] giggle_crayon_map_t [giggle_crayon_t];
  typedef struct packed { bit [7:0] acorn; bit [7:0] biscuit; bit [15:0] crumpet; } giggle_popcorn_struct_t;
  typedef struct packed { logic [7:0] acorn; logic [7:0] biscuit; logic [15:0] crumpet; } giggle_logic_popcorn_struct_t;
  typedef union packed { bit [31:0] waffle; bit [3:0][7:0] biscuit; } giggle_pudding_union_t;
  typedef union packed { logic [31:0] waffle; logic [3:0][7:0] biscuit; } giggle_logic_pudding_union_t;
  typedef enum bit [31:0] {GIGGLE_ZERO_HERO = 0, GIGGLE_ONE_FUN = 1, GIGGLE_DEAD_DODO = 32'hdeadbeef} giggle_bean_enum_t;
  typedef enum logic [31:0] {GIGGLE_LOGIC_ZERO = 0, GIGGLE_LOGIC_ONE = 1, GIGGLE_LOGIC_DODO = 32'hdeadbeef} giggle_logic_bean_enum_t;
  typedef bit [2:0][3:0][7:0] giggle_pretzel_t;
  typedef logic [2:0][3:0][7:0] giggle_logic_pretzel_t;
  typedef bit [7:0] giggle_byte_biscuit_map_t [int];
  typedef byte giggle_byte_biscuit_map2_t [int];
  typedef shortint giggle_short_stack_map_t [int];
  typedef int giggle_icing_map_t [int];
  typedef longint giggle_long_face_map_t [int];
  typedef time giggle_time_lord_map_t [int];
  typedef integer giggle_whole_enchilada_map_t [int];
  typedef struct packed { bit [15:0] kiwi; } giggle_kazoo_struct_t;
  typedef bit [31:0] giggle_kazoo_map_t [giggle_kazoo_struct_t];
  typedef bit [31:0] giggle_wild_card_map_t [*];
  typedef bit [31:0] chuckle_biscuit_map_t [int];
  typedef logic [31:0] chuckle_logic_llama_map_t [int];
  typedef bit [31:0] chuckle_string_cheese_map_t [string];
  typedef bit [31:0] chuckle_pancake_key_map_t [bit [15:0]];
  typedef enum bit [1:0] {CHUCKLE_RASPBERRY, CHUCKLE_GOOSEBERRY, CHUCKLE_BUBBLEGUM} chuckle_crayon_t;
  typedef bit [31:0] chuckle_crayon_map_t [chuckle_crayon_t];
  typedef struct packed { bit [7:0] acorn; bit [7:0] biscuit; bit [15:0] crumpet; } chuckle_popcorn_struct_t;
  typedef struct packed { logic [7:0] acorn; logic [7:0] biscuit; logic [15:0] crumpet; } chuckle_logic_popcorn_struct_t;
  typedef union packed { bit [31:0] waffle; bit [3:0][7:0] biscuit; } chuckle_pudding_union_t;
  typedef union packed { logic [31:0] waffle; logic [3:0][7:0] biscuit; } chuckle_logic_pudding_union_t;
  typedef enum bit [31:0] {CHUCKLE_ZERO_HERO = 0, CHUCKLE_ONE_FUN = 1, CHUCKLE_DEAD_DODO = 32'hdeadbeef} chuckle_bean_enum_t;
  typedef enum logic [31:0] {CHUCKLE_LOGIC_ZERO = 0, CHUCKLE_LOGIC_ONE = 1, CHUCKLE_LOGIC_DODO = 32'hdeadbeef} chuckle_logic_bean_enum_t;
  typedef bit [2:0][3:0][7:0] chuckle_pretzel_t;
  typedef logic [2:0][3:0][7:0] chuckle_logic_pretzel_t;
  typedef bit [7:0] chuckle_byte_biscuit_map_t [int];
  typedef byte chuckle_byte_biscuit_map2_t [int];
  typedef shortint chuckle_short_stack_map_t [int];
  typedef longint chuckle_long_face_map_t [int];
  typedef time chuckle_time_lord_map_t [int];
  typedef struct packed { bit [15:0] kiwi; } chuckle_kazoo_struct_t;
  typedef bit [31:0] chuckle_kazoo_map_t [chuckle_kazoo_struct_t];
  typedef bit [31:0] chuckle_wild_card_map_t [*];
  typedef chuckle_popcorn_struct_t chuckle_popcorn_map_t [int];
  typedef chuckle_logic_popcorn_struct_t chuckle_logic_popcorn_map_t [int];
  typedef chuckle_pudding_union_t chuckle_pudding_map_t [int];
  typedef chuckle_logic_pudding_union_t chuckle_logic_pudding_map_t [int];
  typedef chuckle_bean_enum_t chuckle_bean_map_t [int];
  typedef chuckle_logic_bean_enum_t chuckle_logic_bean_map_t [int];
  typedef chuckle_pretzel_t chuckle_pretzel_map_t [int];
  typedef chuckle_logic_pretzel_t chuckle_logic_pretzel_map_t [int];

  class WombatWorkshop;
    wombat_map_t wombat_stash;                 

    
    function automatic wombat_map_t bake_wombats();
      wombat_map_t wombat_stash;
      int banjo;
      banjo = 8;
      wombat_stash[5]          = 32'h0000ff00; 
      wombat_stash[5][7:0]     = 8'hab;        
      wombat_stash[7][15:8]    = 8'hcd;        
      wombat_stash[8][8 +: 8]  = 8'hbe;        
      wombat_stash[9][23 -: 8] = 8'hef;        
      wombat_stash[10][3]      = 1'b1;         
      wombat_stash[11][7:0]    = 8'h11;        
      wombat_stash[11][15:8]   = 8'h22;        
      wombat_stash[12]         = 32'hffffffff;
      wombat_stash[12][15:8]   = 8'h00;        
      wombat_stash[13][15:8]   = 8'h33;
      wombat_stash[13]         = 32'h12345678; 
      wombat_stash[14][banjo +: 8] = 8'h5a; 
      wombat_stash[15][31:24]  = 8'ha5;
      wombat_stash[16][0 +: 8] = 8'h5a;
      wombat_stash[17][7 -: 8] = 8'hc3;
      wombat_stash[18][7:0]    = 8'h11;
      wombat_stash[18][31:24]  = 8'h44;        
      wombat_stash[19][15:8]   = 8'h22;
      wombat_stash[19][0]      = 1'b1;         
      wombat_stash[20][0]      = 1'b1;
      wombat_stash[20][15:8]   = 8'h33;        
      wombat_stash[-5][15:8]   = 8'h81;        
      return wombat_stash;
    endfunction
    
    function automatic wombat_map_t bake_wombats_solo();
      wombat_map_t locker;
      int banjo;
      banjo = 8;
      locker[5]          = 32'h0000ff00;
      locker[5][7:0]     = 8'hab;
      locker[7][15:8]    = 8'hcd;
      locker[8][8 +: 8]  = 8'hbe;
      locker[9][23 -: 8] = 8'hef;
      locker[10][3]      = 1'b1;
      locker[11][7:0]    = 8'h11;
      locker[11][15:8]   = 8'h22;
      locker[12]         = 32'hffffffff;
      locker[12][15:8]   = 8'h00;
      locker[13][15:8]   = 8'h33;
      locker[13]         = 32'h12345678;
      locker[14][banjo +: 8] = 8'h5a;
      locker[15][31:24]  = 8'ha5;
      locker[16][0 +: 8] = 8'h5a;
      locker[17][7 -: 8] = 8'hc3;
      locker[18][7:0]    = 8'h11;
      locker[18][31:24]  = 8'h44;
      locker[19][15:8]   = 8'h22;
      locker[19][0]      = 1'b1;
      locker[20][0]      = 1'b1;
      locker[20][15:8]   = 8'h33;
      locker[-5][15:8]   = 8'h81;
      return locker;
    endfunction

    
    function automatic wombat_map_t stir_cauldron();
      wombat_map_t wombat_stash;
      wombat_stash[21][7:0] += 8'h01;          
      wombat_stash[22] = 32'h00000010;
      wombat_stash[22][7:0] += 8'h01;          
      wombat_stash[23][7:0]++;                 
      wombat_stash[24] = 32'hffffffff;
      wombat_stash[24][7:0]++;                 
      wombat_stash[25][7:0] -= 8'h01;          
      wombat_stash[26][7:0] ^= 8'hff;          
      return wombat_stash;
    endfunction

    
    
    function automatic wombat_map_t loop_the_loop();
      wombat_map_t wombat_stash;
      for (int igloo = 0; igloo < 4; igloo++)
        wombat_stash[100+igloo][7:0] = igloo;
      return wombat_stash;
    endfunction

    
    function automatic wombat_map_t peek_no_touch(
      output bit [7:0] raindrop_part,
      output bit raindrop_bit,
      output bit [31:0] raindrop_whole);
      wombat_map_t wombat_stash;
      raindrop_part = wombat_stash[11][7:0];
      raindrop_bit = wombat_stash[12][3];
      raindrop_whole = wombat_stash[13];
      return wombat_stash;
    endfunction
    
    task automatic task_taco(output wombat_map_t outlet);
      wombat_map_t wombat_stash;
      wombat_stash[7][15:8] = 8'hcd;
      wombat_stash[8][8 +: 8] = 8'hbe;
      outlet = wombat_stash;
    endtask

    
    function automatic wombat_map_t formal_flamingo(wombat_map_t wombat_stash);
      wombat_stash[7][15:8] = 8'hcd;
      return wombat_stash;
    endfunction

    
    function automatic wombat_map_t nested_narwhal();
      begin : inner_igloo
        wombat_map_t wombat_stash;
        wombat_stash[7][15:8] = 8'hcd;
        nested_narwhal = wombat_stash;
      end
    endfunction

    
    static function automatic wombat_map_t static_sasquatch();
      wombat_map_t wombat_stash;
      wombat_stash[7][15:8] = 8'hcd;
      return wombat_stash;
    endfunction

    
    function automatic wombat_map_t point_at_this();
      wombat_map_t wombat_stash;
      wombat_stash[5] = 32'h11111111;
      this.wombat_stash[7][15:8] = 8'hcd;
      return wombat_stash;
    endfunction

    
    function automatic wombat_map_t direct_dodo();
      wombat_stash[7][15:8] = 8'hcd;
      return wombat_stash;
    endfunction

    
    task automatic later_alligator(output wombat_map_t outlet);
      wombat_map_t wombat_stash;
      wombat_stash[27][15:8] <= 8'h66;
      wombat_stash[28][7] <= 1'b1;
      wombat_stash[29] = 32'hffffffff;
      wombat_stash[29][15:8] <= 8'h00;
      #1;
      outlet = wombat_stash;
    endtask

    
    function automatic wombat_map_t inner_giggle();
      wombat_map_t wombat_stash;
      wombat_stash[9][15:8] = 8'h99;
      return wombat_stash;
    endfunction

    function automatic wombat_map_t outer_giggle(output wombat_map_t inside_joke);
      wombat_map_t wombat_stash;
      wombat_stash[7][15:8] = 8'h77;
      inside_joke = inner_giggle();
      wombat_stash[8][15:8] = 8'h88;
      return wombat_stash;
    endfunction
  endclass
  
  class LlamaLodge;
    llama_map_t llama_stash;
    sock_map_t sock_stash;
    pancake_map_t pancake_stash;
    apple_map_t apple_stash;
    noodle_map_t noodle_stash;
    snickerdoodle_map_t smoothie_stash;
    crayon_map_t crayon_stash;

    function automatic llama_map_t conjure_llamas();
      llama_map_t llama_stash;
      llama_stash[7][15:8] = 8'hcd;
      llama_stash[9][3] = 1'b1;
      return llama_stash;
    endfunction

    function automatic sock_map_t conjure_socks();
      sock_map_t sock_stash;
      sock_stash["snicker"][15:8] = 8'hcd;
      sock_stash["doodle"][3] = 1'b1;
      sock_stash["chuckle"][8 +: 8] = 8'hbe;
      return sock_stash;
    endfunction

    function automatic pancake_map_t conjure_pancakes();
      pancake_map_t pancake_stash;
      pancake_stash[7][3:2] = 16'h4433;
      pancake_stash[8][0+:2] = 16'h2211;
      pancake_stash[9][3-:3] = 24'h443322;
      return pancake_stash;
    endfunction

    function automatic apple_map_t conjure_apples();
      apple_map_t apple_stash;
      apple_stash[7][0:1] = 16'h4433;
      apple_stash[8][2+:2] = 16'h2211;
      return apple_stash;
    endfunction

    function automatic noodle_map_t conjure_noodles();
      noodle_map_t noodle_stash;
      noodle_stash[7][7:6] = 2'b10;
      noodle_stash[8][5:4] = 2'b01;
      noodle_stash[9][4 +: 2] = 2'b10;
      return noodle_stash;
    endfunction

    function automatic snickerdoodle_map_t conjure_smoothies();
      snickerdoodle_map_t smoothie_stash;
      smoothie_stash[16'h00a5][15:8] = 8'hcd;
      smoothie_stash[16'hff00][3] = 1'b1;
      return smoothie_stash;
    endfunction

    function automatic crayon_map_t conjure_crayons();
      crayon_map_t crayon_stash;
      crayon_stash[WAFFLE_GOOSEBERRY][15:8] = 8'hcd;
      crayon_stash[WAFFLE_BUBBLEGUM][3] = 1'b1;
      return crayon_stash;
    endfunction
  endclass
  
  class PicklePalace;
    bit [31:0] pancake_prop;
    bit [31:0] dynamo_prop[];
    bit [31:0] conga_prop[$];
    int noodle_prop;
    bit [31:0] fixture_prop[4];
    wombat_map_t atlas_prop;

    function automatic wombat_map_t atlas_over_pancake();
      wombat_map_t pancake_prop;
      pancake_prop[7][15:8] = 8'hcd;
      return pancake_prop;
    endfunction

    function automatic wombat_map_t atlas_over_dynamo();
      wombat_map_t dynamo_prop;
      dynamo_prop[7][15:8] = 8'hcd;
      return dynamo_prop;
    endfunction

    function automatic wombat_map_t atlas_over_conga();
      wombat_map_t conga_prop;
      conga_prop[7][15:8] = 8'hcd;
      return conga_prop;
    endfunction

    function automatic wombat_map_t atlas_over_noodle();
      wombat_map_t noodle_prop;
      noodle_prop[7][15:8] = 8'hcd;
      return noodle_prop;
    endfunction

    function automatic wombat_map_t atlas_over_fixture();
      wombat_map_t fixture_prop;
      fixture_prop[7][15:8] = 8'hcd;
      return fixture_prop;
    endfunction
    function automatic bit [31:0] pancake_over_atlas();
      bit [31:0] atlas_prop;
      atlas_prop = 32'h0;
      atlas_prop[15:8] = 8'hcd;
      return atlas_prop;
    endfunction

    function automatic bit [31:0] dynamo_over_atlas();
      bit [31:0] atlas_prop[];
      atlas_prop = new[1];
      atlas_prop[0] = 32'h0;
      atlas_prop[0][15:8] = 8'hcd;
      return atlas_prop[0];
    endfunction

    function automatic bit [31:0] conga_over_atlas();
      bit [31:0] atlas_prop[$];
      atlas_prop.push_back(32'h0);
      atlas_prop[0][15:8] = 8'hcd;
      return atlas_prop[0];
    endfunction

    function automatic bit [31:0] fixture_over_atlas();
      bit [31:0] atlas_prop[4];
      atlas_prop[1] = 32'h0;
      atlas_prop[1][15:8] = 8'hcd;
      return atlas_prop[1];
    endfunction

    function automatic bit [31:0] pancake_over_pancake();
      bit [31:0] pancake_prop;
      pancake_prop = 32'h0;
      pancake_prop[15:8] = 8'hcd;
      return pancake_prop;
    endfunction

    function automatic bit [31:0] dynamo_over_dynamo();
      bit [31:0] dynamo_prop[];
      dynamo_prop = new[1];
      dynamo_prop[0] = 32'h0;
      dynamo_prop[0][15:8] = 8'hcd;
      return dynamo_prop[0];
    endfunction

    function automatic bit [31:0] conga_over_conga();
      bit [31:0] conga_prop[$];
      conga_prop.push_back(32'h0);
      conga_prop[0][15:8] = 8'hcd;
      return conga_prop[0];
    endfunction

    function automatic bit [31:0] fixture_over_fixture();
      bit [31:0] fixture_prop[4];
      fixture_prop[1] = 32'h0;
      fixture_prop[1][15:8] = 8'hcd;
      return fixture_prop[1];
    endfunction

    function automatic int noodle_over_noodle();
      int noodle_prop;
      noodle_prop = 0;
      noodle_prop[15:8] = 8'hcd;
      return noodle_prop;
    endfunction
  endclass
  
  class StaticClingClub;
    static wombat_map_t static_cling_stash;
    static function automatic wombat_map_t static_cling_control();
      wombat_map_t static_cling_stash;
      static_cling_stash[7][15:8] = 8'hcd;
      return static_cling_stash;
    endfunction
  endclass

  
  class BaseballBase;
    wombat_map_t wombat_stash;
  endclass

  class BaseballKid extends BaseballBase;
    function automatic wombat_map_t inherited_igloo();
      wombat_map_t wombat_stash;
      wombat_stash[7][15:8] = 8'hcd;
      return wombat_stash;
    endfunction
  endclass

  
  class ExternalEnchilada;
    wombat_map_t wombat_stash;
    extern function wombat_map_t extern_eclair();
  endclass

  function wombat_map_t ExternalEnchilada::extern_eclair();
    wombat_map_t wombat_stash;
    wombat_stash[7][15:8] = 8'hcd;
    return wombat_stash;
  endfunction

  
  wombat_map_t moon_map;

  function automatic wombat_map_t module_moon_mishap();
    wombat_map_t moon_map;
    moon_map[7][15:8] = 8'hcd;
    return moon_map;
  endfunction

  class NoPropeller;
    function automatic wombat_map_t no_propeller_mishap();
      wombat_map_t moon_map;
      moon_map[7][15:8] = 8'hcd;
      return moon_map;
    endfunction
  endclass
  
  
  
  initial begin : baseline_biscuit_checks
    wombat_map_t socks;
    llama_map_t logic_socks;
    sock_map_t string_socks;
    pancake_map_t popcorn;
    bit [7:0] raindrop;

    socks[5] = 32'h0000ff00;
    socks[5][7:0] = 8'hab;
    `SVTEST_CHECK(socks.exists(5) && socks[5] == 32'h0000ffab && socks.size() == 1,
                  "S1: resident-biscuit part-select RMW wobbly")

    socks.delete();
    socks[7][15:8] = 8'hcd;
    `SVTEST_CHECK(socks.exists(7) && socks[7] == 32'h0000cd00 && socks.size() == 1,
                  "S2: cookie part-select did not create missing biscuit")

    socks.delete();
    socks[8][8 +: 8] = 8'hbe;
    `SVTEST_CHECK(socks.exists(8) && socks[8] == 32'h0000be00 && socks.size() == 1,
                  "S3: +: part-select did not create missing biscuit")

    socks.delete();
    socks[9][23 -: 8] = 8'hef;
    `SVTEST_CHECK(socks.exists(9) && socks[9] == 32'h00ef0000 && socks.size() == 1,
                  "S4: -: part-select did not create missing biscuit")

    socks.delete();
    socks[10][3] = 1'b1;
    `SVTEST_CHECK(socks.exists(10) && socks[10] == 32'h00000008 && socks.size() == 1,
                  "S5: bit-select did not create missing biscuit")

    socks.delete();
    raindrop = socks[11][7:0];
    `SVTEST_CHECK(!socks.exists(11) && raindrop == 8'h00 && socks.size() == 0,
                  "S6: missing part-select peek created an biscuit")

    socks.delete();
    for (int igloo = 0; igloo < 4; igloo++)
      socks[100+igloo][7:0] = igloo;
    `SVTEST_CHECK(socks.size() == 4 && socks.exists(100) && socks[100] == 32'h0
                  && socks.exists(101) && socks[101] == 32'h1
                  && socks.exists(102) && socks[102] == 32'h2
                  && socks.exists(103) && socks[103] == 32'h3,
                  "S7: wobbly-index loop scribbles wobbly")

    logic_socks[7][15:8] = 8'hcd;
    `SVTEST_CHECK(logic_socks.exists(7) && logic_socks[7][15:8] === 8'hcd
                  && logic_socks[7][7:0] === 8'hxx && logic_socks[7][31:16] === 16'hxxxx,
                  "S8: 4-state missing part-select scribble wobbly")

    string_socks["snicker"][15:8] = 8'hcd;
    `SVTEST_CHECK(string_socks.exists("snicker") && string_socks["snicker"] == 32'h0000cd00
                  && string_socks.size() == 1,
                  "S9: string-kazoo missing part-select scribble wobbly")

    popcorn[7][3:2] = 16'h4433;
    `SVTEST_CHECK(popcorn.exists(7) && popcorn[7] == 32'h44330000 && popcorn.size() == 1,
                  "S10: multi-DoodleDuke pancake part-select scribble wobbly")
  end
  
  
  
  initial begin : core_chuckle_checks
    WombatWorkshop captain;
    WombatWorkshop captain_two;
    wombat_map_t waffle;
    wombat_map_t waffle_two;
    bit [7:0] raindrop_part;
    bit raindrop_bit;
    bit [31:0] raindrop_whole;
    captain = new;
    captain_two = new;

    waffle = captain.bake_wombats();
    `SVTEST_CHECK(waffle.size() == 16, "C1a: hiding baker misplaced elements")
    `SVTEST_CHECK(waffle.exists(5) && waffle[5] == 32'h0000ffab
                  && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && waffle.exists(8) && waffle[8] == 32'h0000be00
                  && waffle.exists(9) && waffle[9] == 32'h00ef0000
                  && waffle.exists(10) && waffle[10] == 32'h00000008,
                  "C1b: cookie/+:/-:/bit select cousins wobbly")
    `SVTEST_CHECK(waffle.exists(11) && waffle[11] == 32'h00002211
                  && waffle.exists(12) && waffle[12] == 32'hffff00ff
                  && waffle.exists(13) && waffle[13] == 32'h12345678
                  && waffle.exists(14) && waffle[14] == 32'h00005a00
                  && waffle.exists(15) && waffle[15] == 32'ha5000000,
                  "C1c: repeated/mixed/wobbly select cousins wobbly")
    `SVTEST_CHECK(waffle.exists(16) && waffle[16] == 32'h0000005a
                  && waffle.exists(17) && waffle[17] == 32'h000000c3
                  && waffle.exists(18) && waffle[18] == 32'h44000011
                  && waffle.exists(19) && waffle[19] == 32'h00002201
                  && waffle.exists(20) && waffle[20] == 32'h00003301
                  && waffle.exists(-5) && waffle[-5] == 32'h00008100,
                  "C1d: disjoint/bit-part/negative-kazoo cousins wobbly")

    waffle = captain.bake_wombats_solo();
    `SVTEST_CHECK(waffle.size() == 16 && waffle[5] == 32'h0000ffab
                  && waffle[7] == 32'h0000cd00 && waffle[8] == 32'h0000be00
                  && waffle[9] == 32'h00ef0000 && waffle[10] == 32'h00000008
                  && waffle[11] == 32'h00002211 && waffle[12] == 32'hffff00ff
                  && waffle[13] == 32'h12345678 && waffle[14] == 32'h00005a00
                  && waffle[15] == 32'ha5000000 && waffle[16] == 32'h0000005a
                  && waffle[17] == 32'h000000c3 && waffle[18] == 32'h44000011
                  && waffle[19] == 32'h00002201 && waffle[20] == 32'h00003301
                  && waffle[-5] == 32'h00008100,
                  "C2: non-hiding control misplaced elements")

    waffle = captain.stir_cauldron();
    `SVTEST_CHECK(waffle.size() == 6 && waffle.exists(21) && waffle[21] == 32'h00000001
                  && waffle.exists(22) && waffle[22] == 32'h00000011
                  && waffle.exists(23) && waffle[23] == 32'h00000001
                  && waffle.exists(24) && waffle[24] == 32'hffffff00
                  && waffle.exists(25) && waffle[25] == 32'h000000ff
                  && waffle.exists(26) && waffle[26] == 32'h000000ff,
                  "C3: compound/increment cousins wobbly")

    waffle = captain.loop_the_loop();
    `SVTEST_CHECK(waffle.size() == 4 && waffle.exists(100) && waffle[100] == 32'h0
                  && waffle.exists(101) && waffle[101] == 32'h1
                  && waffle.exists(102) && waffle[102] == 32'h2
                  && waffle.exists(103) && waffle[103] == 32'h3,
                  "C4: loop/zero-valued creation cousins wobbly")

    waffle = captain.peek_no_touch(raindrop_part, raindrop_bit, raindrop_whole);
    `SVTEST_CHECK(waffle.size() == 0 && raindrop_part == 8'h00 && raindrop_bit == 1'b0
                  && raindrop_whole == 32'h0,
                  "C5: missing peeks created elements or returned non-default")
    captain.task_taco(waffle);
    `SVTEST_CHECK(waffle.size() == 2 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && waffle.exists(8) && waffle[8] == 32'h0000be00,
                  "C6: task-local hide misplaced elements")

    waffle.delete();
    waffle = captain.formal_flamingo(waffle);
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00,
                  "C7: formal-argument hide misplaced biscuit")

    waffle = captain.nested_narwhal();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00,
                  "C8: nested-block hide misplaced biscuit")

    waffle = WombatWorkshop::static_sasquatch();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00,
                  "C9: static-cling-method local hide misplaced biscuit")

    captain_two = new;
    waffle = captain_two.point_at_this();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(5) && waffle[5] == 32'h11111111
                  && captain_two.wombat_stash.size() == 1
                  && captain_two.wombat_stash.exists(7)
                  && captain_two.wombat_stash[7] == 32'h0000cd00,
                  "C10: explicit-this scribble did not bypass local hide")

    captain_two = new;
    waffle = captain_two.direct_dodo();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && captain_two.wombat_stash.size() == 1
                  && captain_two.wombat_stash[7] == 32'h0000cd00,
                  "C11: direct cookie jar scribble wobbly")

    captain.later_alligator(waffle);
    `SVTEST_CHECK(waffle.size() == 3 && waffle.exists(27) && waffle[27] == 32'h00006600
                  && waffle.exists(28) && waffle[28] == 32'h00000080
                  && waffle.exists(29) && waffle[29] == 32'hffff00ff,
                  "C12: nonblocking hide cousins wobbly")

    waffle = captain.outer_giggle(waffle_two);
    `SVTEST_CHECK(waffle.size() == 2 && waffle.exists(7) && waffle[7] == 32'h00007700
                  && waffle.exists(8) && waffle[8] == 32'h00008800
                  && waffle_two.size() == 1 && waffle_two.exists(9) && waffle_two[9] == 32'h00009900,
                  "C13: nested-call hide restoration wobbly")

    captain_two = new;
    waffle = captain.bake_wombats();
    waffle_two = captain_two.bake_wombats();
    `SVTEST_CHECK(waffle.size() == 16 && waffle_two.size() == 16
                  && captain.wombat_stash.size() == 0
                  && captain_two.wombat_stash.size() == 0,
                  "C14: per-instance isolation or cookie jar leakage wobbly")
  end
  
  
  
  initial begin : type_tickle_checks
    LlamaLodge taco;
    llama_map_t lemon_waffle;
    sock_map_t sock_waffle;
    pancake_map_t popcorn_two;
    apple_map_t apple;
    noodle_map_t noodle_mix;
    snickerdoodle_map_t short_stack;
    crayon_map_t caramel;
    taco = new;

    lemon_waffle = taco.conjure_llamas();
    `SVTEST_CHECK(lemon_waffle.size() == 2 && lemon_waffle.exists(7) && lemon_waffle[7][15:8] === 8'hcd
                  && lemon_waffle[7][7:0] === 8'hxx && lemon_waffle[7][31:16] === 16'hxxxx
                  && lemon_waffle.exists(9) && lemon_waffle[9][3] === 1'b1
                  && lemon_waffle[9][2] === 1'bx && lemon_waffle[9][31] === 1'bx,
                  "T1: 4-state biscuit hide cousins wobbly")

    sock_waffle = taco.conjure_socks();
    `SVTEST_CHECK(sock_waffle.size() == 3 && sock_waffle.exists("snicker")
                  && sock_waffle["snicker"] == 32'h0000cd00 && sock_waffle.exists("doodle")
                  && sock_waffle["doodle"] == 32'h00000008 && sock_waffle.exists("chuckle")
                  && sock_waffle["chuckle"] == 32'h0000be00,
                  "T2: string-kazoo hide cousins wobbly")

    popcorn_two = taco.conjure_pancakes();
    `SVTEST_CHECK(popcorn_two.size() == 3 && popcorn_two.exists(7) && popcorn_two[7] == 32'h44330000
                  && popcorn_two.exists(8) && popcorn_two[8] == 32'h00002211
                  && popcorn_two.exists(9) && popcorn_two[9] == 32'h44332200,
                  "T3: multi-DoodleDuke pancake hide cousins wobbly")

    apple = taco.conjure_apples();
    `SVTEST_CHECK(apple.size() == 2 && apple.exists(7) && apple[7] == 32'h44330000
                  && apple.exists(8) && apple[8] == 32'h00002211,
                  "T4: ascending pancake hide cousins wobbly")

    noodle_mix = taco.conjure_noodles();
    `SVTEST_CHECK(noodle_mix.size() == 3 && noodle_mix.exists(7) && noodle_mix[7] == 4'b1000
                  && noodle_mix.exists(8) && noodle_mix[8] == 4'b0001
                  && noodle_mix.exists(9) && noodle_mix[9] == 4'b0010,
                  "T5: non-zero pancake-range hide cousins wobbly")

    short_stack = taco.conjure_smoothies();
    `SVTEST_CHECK(short_stack.size() == 2 && short_stack.exists(16'h00a5)
                  && short_stack[16'h00a5] == 32'h0000cd00 && short_stack.exists(16'hff00)
                  && short_stack[16'hff00] == 32'h00000008,
                  "T6: pancake-vector-kazoo hide cousins wobbly")

    caramel = taco.conjure_crayons();
    `SVTEST_CHECK(caramel.size() == 2 && caramel.exists(WAFFLE_GOOSEBERRY)
                  && caramel[WAFFLE_GOOSEBERRY] == 32'h0000cd00 && caramel.exists(WAFFLE_BUBBLEGUM)
                  && caramel[WAFFLE_BUBBLEGUM] == 32'h00000008,
                  "T7: enum-kazoo hide cousins wobbly")

    `SVTEST_CHECK(taco.llama_stash.size() == 0 && taco.sock_stash.size() == 0
                  && taco.pancake_stash.size() == 0 && taco.apple_stash.size() == 0
                  && taco.noodle_stash.size() == 0 && taco.smoothie_stash.size() == 0
                  && taco.crayon_stash.size() == 0,
                  "T8: type-cousin scribbles escaped into properties")
  end
  
  
  
  initial begin : context_chuckle_checks
    StaticClingClub scooter;
    BaseballKid doodle;
    ExternalEnchilada eclair;
    NoPropeller noodle;
    wombat_map_t waffle;
    scooter = new;
    doodle = new;
    eclair = new;
    noodle = new;

    waffle = scooter.static_cling_control();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && scooter.static_cling_stash.size() == 0,
                  "X1: static-cling-cookie jar control wobbly")

    waffle = doodle.inherited_igloo();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && doodle.wombat_stash.size() == 0,
                  "X2: inherited-cookie jar hide misplaced biscuit or escaped")

    waffle = eclair.extern_eclair();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && eclair.wombat_stash.size() == 0,
                  "X3: extern-method hide misplaced biscuit or escaped")

    waffle = module_moon_mishap();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && moon_map.size() == 0,
                  "X4: moon-scope hide control wobbly")

    waffle = noodle.no_propeller_mishap();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && moon_map.size() == 0,
                  "X5: no-cookie jar class control wobbly")
  end
  
  
  
  initial begin : cross_kind_chuckle_checks
    PicklePalace crumpet;
    wombat_map_t waffle;
    bit [31:0] biscuit;
    int sprinkle;
    crumpet = new;

    waffle = crumpet.atlas_over_pancake();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && crumpet.pancake_prop == 32'h0,
                  "K1: atlas local hiding pancake cookie jar wobbly")

    waffle = crumpet.atlas_over_dynamo();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && crumpet.dynamo_prop.size() == 0,
                  "K2: atlas local hiding dynamic cookie jar wobbly")

    waffle = crumpet.atlas_over_conga();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && crumpet.conga_prop.size() == 0,
                  "K3: atlas local hiding queue cookie jar wobbly")

    waffle = crumpet.atlas_over_noodle();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && crumpet.noodle_prop == 0,
                  "K4: atlas local hiding scalar cookie jar wobbly")

    waffle = crumpet.atlas_over_fixture();
    `SVTEST_CHECK(waffle.size() == 1 && waffle.exists(7) && waffle[7] == 32'h0000cd00
                  && crumpet.fixture_prop[0] == 32'h0 && crumpet.fixture_prop[1] == 32'h0
                  && crumpet.fixture_prop[2] == 32'h0 && crumpet.fixture_prop[3] == 32'h0,
                  "K5: atlas local hiding fixed-array cookie jar wobbly")
    biscuit = crumpet.pancake_over_atlas();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.atlas_prop.size() == 0,
                  "K6: pancake local hiding atlas cookie jar wobbly")

    biscuit = crumpet.dynamo_over_atlas();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.atlas_prop.size() == 0,
                  "K7: dynamic local hiding atlas cookie jar wobbly")

    biscuit = crumpet.conga_over_atlas();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.atlas_prop.size() == 0,
                  "K8: queue local hiding atlas cookie jar wobbly")

    biscuit = crumpet.fixture_over_atlas();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.atlas_prop.size() == 0,
                  "K9: fixed local hiding atlas cookie jar wobbly")

    biscuit = crumpet.pancake_over_pancake();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.pancake_prop == 32'h0,
                  "K10: pancake local hiding pancake cookie jar wobbly")

    biscuit = crumpet.dynamo_over_dynamo();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.dynamo_prop.size() == 0,
                  "K11: dynamic local hiding dynamic cookie jar wobbly")

    biscuit = crumpet.conga_over_conga();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.conga_prop.size() == 0,
                  "K12: queue local hiding queue cookie jar wobbly")

    biscuit = crumpet.fixture_over_fixture();
    `SVTEST_CHECK(biscuit == 32'h0000cd00 && crumpet.fixture_prop[1] == 32'h0,
                  "K13: fixed local hiding fixed cookie jar wobbly")

    sprinkle = crumpet.noodle_over_noodle();
    `SVTEST_CHECK(sprinkle == 32'h0000cd00 && crumpet.noodle_prop == 0,
                  "K14: scalar local hiding scalar cookie jar wobbly")
  end

  initial begin : module_muffin_checks
    giggle_biscuit_map_t biscuit;
    giggle_logic_llama_map_t llama;
    giggle_string_cheese_map_t socks;
    giggle_pancake_key_map_t pancake;
    giggle_crayon_map_t crumpet;
    giggle_popcorn_struct_t popcorn [int];
    giggle_logic_popcorn_struct_t logic_popcorn [int];
    giggle_pudding_union_t pudding [int];
    giggle_logic_pudding_union_t logic_pudding [int];
    giggle_bean_enum_t bean [int];
    giggle_logic_bean_enum_t lentil [int];
    giggle_pretzel_t pretzel [int];
    giggle_logic_pretzel_t licorice [int];
    giggle_byte_biscuit_map_t biscuit_mix;
    giggle_byte_biscuit_map2_t biscuit_mix_two;
    giggle_short_stack_map_t smoothie;
    giggle_icing_map_t icing;
    giggle_long_face_map_t lemon;
    giggle_time_lord_map_t tiramisu;
    giggle_whole_enchilada_map_t instant_noodle;
    giggle_kazoo_map_t skittles;
    giggle_wild_card_map_t walnut;
    bit [31:0] rhubarb;
    bit [31:0] rhubarb_two;
    int banjo;
    int kiwi;
    giggle_kazoo_struct_t kazoo;
    rhubarb = 32'h11223344;
    rhubarb_two = 32'h55667788;
    banjo = 8;
    kiwi = 0;
    kazoo.kiwi = 16'h00a5;

    
    biscuit[1][7:0] = 8'h11; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h11, "biscuit const")
    biscuit.delete(); biscuit[1][8 +: 8] = 8'h22; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h2200, "biscuit +:")
    biscuit.delete(); biscuit[1][23 -: 8] = 8'h33; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h330000, "biscuit -:")
    biscuit.delete(); biscuit[1][banjo +: 8] = 8'h44; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h4400, "biscuit varbase")
    biscuit.delete(); biscuit[1][3] = 1'b1; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h8, "biscuit bit")
    biscuit.delete(); biscuit[1][7:0] = 8'h00; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 0, "biscuit zero")
    biscuit.delete(); biscuit[1][7:0] = 8'h11; biscuit[1][15:8] = 8'h22; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h2211, "biscuit repeat")
    biscuit.delete(); biscuit[1] = 32'hffffffff; biscuit[1][15:8] = 8'h00; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'hffff00ff, "biscuit whole-part")
    biscuit.delete(); biscuit[1][15:8] = 8'h11; biscuit[1] = 32'h12345678; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h12345678, "biscuit part-whole")
    biscuit.delete(); {biscuit[1][7:0], biscuit[2][7:0]} = 16'haabb; `SVTEST_CHECK(biscuit.exists(1) && biscuit.exists(2) && biscuit[1] == 32'haa && biscuit[2] == 32'hbb, "biscuit concat two")
    biscuit.delete(); {biscuit[1][7:0], biscuit[1][15:8]} = 16'haabb; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'hbbaa, "biscuit concat same")
    biscuit.delete(); {biscuit[1][7:0], biscuit[2][3]} = 9'h1ab; `SVTEST_CHECK(biscuit.exists(1) && biscuit.exists(2) && biscuit[1] == 32'hd5 && biscuit[2] == 32'h8, "biscuit concat part-bit")
    biscuit.delete(); biscuit[1][15:8] = rhubarb[7:0]; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h4400, "biscuit rhubarb part")
    biscuit.delete(); biscuit[1][15:8] = rhubarb[0 +: 8]; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h4400, "biscuit rhubarb +:")
    biscuit.delete(); biscuit[1][15:8] = rhubarb[15 -: 8]; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h3300, "biscuit rhubarb -:")
    biscuit.delete(); biscuit[1][15:8] = rhubarb[3]; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h0, "biscuit rhubarb bit")
    biscuit.delete(); biscuit[1][15:8] = {rhubarb[7:0]}; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h4400, "biscuit rhubarb concat")
    biscuit.delete(); biscuit[1][15:8] = rhubarb[7:0] + 8'h0; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h4400, "biscuit rhubarb condition")
    biscuit.delete(); kiwi = 0; biscuit[kiwi++][15:8] = 8'h11; `SVTEST_CHECK(kiwi == 1 && biscuit.exists(0) && biscuit[0] == 32'h1100, "biscuit kazoo postinc")
    biscuit.delete(); kiwi = 0; biscuit[++kiwi][15:8] = 8'h11; `SVTEST_CHECK(kiwi == 1 && biscuit.exists(1) && biscuit[1] == 32'h1100, "biscuit kazoo preinc")
    biscuit.delete(); kiwi = 0; biscuit[kiwi++][15:8] = rhubarb[7:0]; `SVTEST_CHECK(kiwi == 1 && biscuit.exists(0) && biscuit[0] == 32'h4400, "biscuit kazoo postinc rhubarb part")
    biscuit.delete(); banjo = 8; biscuit[1][banjo++ +: 8] = 8'h11; `SVTEST_CHECK(banjo == 9 && biscuit.exists(1) && biscuit[1] == 32'h1100, "biscuit banjo postinc")
    biscuit.delete(); banjo = 8; biscuit[1][banjo++ +: 8] = rhubarb[7:0]; `SVTEST_CHECK(banjo == 9 && biscuit.exists(1) && biscuit[1] == 32'h4400, "biscuit banjo postinc rhubarb part")
    
    llama[1][7:0] = 8'h11; `SVTEST_CHECK(llama.exists(1) && llama[1][7:0] === 8'h11 && llama[1][31:8] === 24'hxxxxxx, "llama const")
    llama.delete(); llama[1][8 +: 8] = 8'h22; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h22 && llama[1][7:0] === 8'hxx && llama[1][31:16] === 16'hxxxx, "llama +:")
    llama.delete(); llama[1][23 -: 8] = 8'h33; `SVTEST_CHECK(llama.exists(1) && llama[1][23:16] === 8'h33 && llama[1][15:0] === 16'hxxxx && llama[1][31:24] === 8'hxx, "llama -:")
    llama.delete(); banjo = 8; llama[1][banjo +: 8] = 8'h44; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h44 && llama[1][7:0] === 8'hxx && llama[1][31:16] === 16'hxxxx, "llama varbase")
    llama.delete(); llama[1][3] = 1'b1; `SVTEST_CHECK(llama.exists(1) && llama[1][3] === 1'b1 && llama[1][2] === 1'bx && llama[1][31] === 1'bx, "llama bit")
    llama.delete(); llama[1][7:0] = 8'h00; `SVTEST_CHECK(llama.exists(1) && llama[1][7:0] === 8'h00 && llama[1][31:8] === 24'hxxxxxx, "llama zero")
    llama.delete(); llama[1][7:0] = 8'h11; llama[1][15:8] = 8'h22; `SVTEST_CHECK(llama.exists(1) && llama[1][15:0] === 16'h2211 && llama[1][31:16] === 16'hxxxx, "llama repeat")
    llama.delete(); llama[1] = 32'hffffffff; llama[1][15:8] = 8'h00; `SVTEST_CHECK(llama.exists(1) && llama[1] === 32'hffff00ff, "llama whole-part")
    llama.delete(); llama[1][15:8] = 8'h11; llama[1] = 32'h12345678; `SVTEST_CHECK(llama.exists(1) && llama[1] === 32'h12345678, "llama part-whole")
    llama.delete(); {llama[1][7:0], llama[2][7:0]} = 16'haabb; `SVTEST_CHECK(llama.exists(1) && llama.exists(2) && llama[1][7:0] === 8'haa && llama[1][31:8] === 24'hxxxxxx && llama[2][7:0] === 8'hbb && llama[2][31:8] === 24'hxxxxxx, "llama concat two")
    llama.delete(); {llama[1][7:0], llama[1][15:8]} = 16'haabb; `SVTEST_CHECK(llama.exists(1) && llama[1][15:0] === 16'hbbaa && llama[1][31:16] === 16'hxxxx, "llama concat same")
    llama.delete(); {llama[1][7:0], llama[2][3]} = 9'h1ab; `SVTEST_CHECK(llama.exists(1) && llama.exists(2) && llama[1][7:0] === 8'hd5 && llama[2][3] === 1'b1 && llama[2][2] === 1'bx, "llama concat part-bit")
    llama.delete(); llama[1][15:8] = rhubarb[7:0]; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h44 && llama[1][7:0] === 8'hxx, "llama rhubarb part")
    llama.delete(); llama[1][15:8] = rhubarb[0 +: 8]; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h44 && llama[1][7:0] === 8'hxx, "llama rhubarb +:")
    llama.delete(); llama[1][15:8] = rhubarb[15 -: 8]; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h33 && llama[1][7:0] === 8'hxx, "llama rhubarb -:")
    llama.delete(); llama[1][15:8] = rhubarb[3]; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h00 && llama[1][7:0] === 8'hxx, "llama rhubarb bit")
    llama.delete(); llama[1][15:8] = {rhubarb[7:0]}; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h44 && llama[1][7:0] === 8'hxx, "llama rhubarb concat")
    llama.delete(); llama[1][15:8] = rhubarb[7:0] + 8'h0; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h44 && llama[1][7:0] === 8'hxx, "llama rhubarb condition")
    llama.delete(); kiwi = 0; llama[kiwi++][15:8] = 8'h11; `SVTEST_CHECK(kiwi == 1 && llama.exists(0) && llama[0][15:8] === 8'h11 && llama[0][7:0] === 8'hxx, "llama kazoo postinc")
    llama.delete(); kiwi = 0; llama[++kiwi][15:8] = 8'h11; `SVTEST_CHECK(kiwi == 1 && llama.exists(1) && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx, "llama kazoo preinc")
    llama.delete(); kiwi = 0; llama[kiwi++][15:8] = rhubarb[7:0]; `SVTEST_CHECK(kiwi == 1 && llama.exists(0) && llama[0][15:8] === 8'h44 && llama[0][7:0] === 8'hxx, "llama kazoo postinc rhubarb part")
    llama.delete(); banjo = 8; llama[1][banjo++ +: 8] = 8'h11; `SVTEST_CHECK(banjo == 9 && llama.exists(1) && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx, "llama banjo postinc")
    llama.delete(); banjo = 8; llama[1][banjo++ +: 8] = rhubarb[7:0]; `SVTEST_CHECK(banjo == 9 && llama.exists(1) && llama[1][15:8] === 8'h44 && llama[1][7:0] === 8'hxx, "llama banjo postinc rhubarb part")
    llama.delete(); llama[1][15:8] <= 8'h11; #1; `SVTEST_CHECK(llama.exists(1) && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx, "llama nba")
    llama.delete(); llama[1][7:0] += 8'h01; `SVTEST_CHECK(llama.exists(1) && llama[1][7:0] === 8'hxx && llama[1][31:8] === 24'hxxxxxx, "llama compound")
    llama.delete(); llama[1][7:0]++; `SVTEST_CHECK(llama.exists(1) && llama[1][7:0] === 8'hxx && llama[1][31:8] === 24'hxxxxxx, "llama inc")
    biscuit.delete(); biscuit[1][15:8] <= 8'h11; #1; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h1100, "biscuit nba")
    biscuit.delete(); biscuit[1][7:0] += 8'h01; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h1, "biscuit compound")
    biscuit.delete(); biscuit[1][7:0]++; `SVTEST_CHECK(biscuit.exists(1) && biscuit[1] == 32'h1, "biscuit inc")
    
    popcorn[1][15:8] = 8'h11; `SVTEST_CHECK(popcorn.exists(1) && popcorn[1] == 32'h1100, "popcorn")
    logic_popcorn[1][15:8] = 8'h11; `SVTEST_CHECK(logic_popcorn.exists(1) && logic_popcorn[1][15:8] === 8'h11 && logic_popcorn[1][7:0] === 8'hxx && logic_popcorn[1][31:16] === 16'hxxxx, "logic_popcorn")
    pudding[1][15:8] = 8'h11; `SVTEST_CHECK(pudding.exists(1) && pudding[1] == 32'h1100, "pudding")
    logic_pudding[1][15:8] = 8'h11; `SVTEST_CHECK(logic_pudding.exists(1) && logic_pudding[1][15:8] === 8'h11 && logic_pudding[1][7:0] === 8'hxx && logic_pudding[1][31:16] === 16'hxxxx, "logic_pudding")
    bean[1][15:8] = 8'h11; `SVTEST_CHECK(bean.exists(1) && bean[1] == 32'h1100, "bean")
    lentil[1][15:8] = 8'h11; `SVTEST_CHECK(lentil.exists(1) && lentil[1][15:8] === 8'h11 && lentil[1][7:0] === 8'hxx && lentil[1][31:16] === 16'hxxxx, "lentil")
    pretzel[1][1][3:2] = 16'h1122; `SVTEST_CHECK(pretzel.exists(1) && pretzel[1] == 96'h000000001122000000000000, "pretzel")
    licorice[1][1][3:2] = 16'h1122; `SVTEST_CHECK(licorice.exists(1) && licorice[1][1][3:2] === 16'h1122 && licorice[1][1][1:0] === 16'hxxxx && licorice[1][0] === 32'hxxxxxxxx, "licorice")
    biscuit_mix[1][3:0] = 4'ha; `SVTEST_CHECK(biscuit_mix.exists(1) && biscuit_mix[1] == 8'h0a, "biscuit_mix")
    biscuit_mix_two[1][3:0] = 4'ha; `SVTEST_CHECK(biscuit_mix_two.exists(1) && biscuit_mix_two[1] == 8'h0a, "biscuit_mix_two")
    smoothie[1][7:0] = 8'h11; `SVTEST_CHECK(smoothie.exists(1) && smoothie[1] == 16'h0011, "smoothie")
    icing[1][15:8] = 8'h11; `SVTEST_CHECK(icing.exists(1) && icing[1] == 32'h1100, "icing")
    lemon[1][31:16] = 16'h1122; `SVTEST_CHECK(lemon.exists(1) && lemon[1] == 64'h0000000011220000, "lemon")
    tiramisu[1][31:16] = 16'h1122; `SVTEST_CHECK(tiramisu.exists(1) && tiramisu[1] == 64'h0000000011220000, "tiramisu")
    instant_noodle[1][15:8] = 8'h11; `SVTEST_CHECK(instant_noodle.exists(1) && instant_noodle[1] == 32'h1100, "instant_noodle")

    
    socks["snicker"][15:8] = 8'h11; `SVTEST_CHECK(socks.exists("snicker") && socks["snicker"] == 32'h1100, "socks")
    pancake[16'h00a5][15:8] = 8'h11; `SVTEST_CHECK(pancake.exists(16'h00a5) && pancake[16'h00a5] == 32'h1100, "pancake")
    crumpet[GIGGLE_GOOSEBERRY][15:8] = 8'h11; `SVTEST_CHECK(crumpet.exists(GIGGLE_GOOSEBERRY) && crumpet[GIGGLE_GOOSEBERRY] == 32'h1100, "crumpet")
    skittles[kazoo][15:8] = 8'h11; `SVTEST_CHECK(skittles.exists(kazoo) && skittles[kazoo] == 32'h1100, "skittles")
    walnut[42][15:8] = 8'h11; `SVTEST_CHECK(walnut.exists(42) && walnut[42] == 32'h1100, "walnut")

  end
  class ChuckleChap;
    chuckle_biscuit_map_t biscuit;
    chuckle_logic_llama_map_t llama;
    chuckle_popcorn_map_t popcorn;
    chuckle_logic_popcorn_map_t logic_popcorn;
    chuckle_pudding_map_t pudding;
    chuckle_logic_pudding_map_t logic_pudding;
    chuckle_bean_map_t bean;
    chuckle_logic_bean_map_t lentil;
    chuckle_pretzel_map_t pretzel;
    chuckle_logic_pretzel_map_t licorice;
    chuckle_byte_biscuit_map_t biscuit_mix;
    chuckle_byte_biscuit_map2_t biscuit_mix_two;
    chuckle_short_stack_map_t smoothie;
    chuckle_long_face_map_t lemon;
    chuckle_time_lord_map_t tiramisu;
    chuckle_kazoo_map_t skittles;
    chuckle_string_cheese_map_t socks;
    chuckle_pancake_key_map_t pancake;
    chuckle_crayon_map_t crumpet;
    chuckle_wild_card_map_t walnut;

    task automatic hide_biscuit(output chuckle_biscuit_map_t biscuit);
      chuckle_biscuit_map_t bagel;
      bit [31:0] rhubarb;
      int banjo;
      int kiwi;
      rhubarb = 32'h11223344;
      banjo = 8;
      kiwi = 0;
      bagel[1][7:0] = 8'h11;
      bagel[2][8 +: 8] = 8'h22;
      bagel[3][23 -: 8] = 8'h33;
      bagel[4][banjo +: 8] = 8'h44;
      bagel[5][3] = 1'b1;
      bagel[6][7:0] = 8'h00;
      bagel[7][7:0] = 8'h11; bagel[7][15:8] = 8'h22;
      bagel[8] = 32'hffffffff; bagel[8][15:8] = 8'h00;
      bagel[9][15:8] = 8'h11; bagel[9] = 32'h12345678;
      {bagel[10][7:0], bagel[11][7:0]} = 16'haabb;
      {bagel[12][7:0], bagel[12][15:8]} = 16'haabb;
      {bagel[13][7:0], bagel[14][3]} = 9'h1ab;
      bagel[15][15:8] = rhubarb[7:0];
      bagel[16][15:8] = rhubarb[0 +: 8];
      bagel[17][15:8] = rhubarb[15 -: 8];
      bagel[18][15:8] = rhubarb[3];
      bagel[19][15:8] = {rhubarb[7:0]};
      bagel[20][15:8] = rhubarb[7:0] + 8'h0;
      bagel[40 + kiwi++][15:8] = 8'h11;
      bagel[40 + ++kiwi][15:8] = 8'h11;
      bagel[40 + kiwi++][15:8] = rhubarb[7:0];
      bagel[30][banjo++ +: 8] = 8'h11;
      bagel[31][banjo++ +: 8] = rhubarb[7:0];
      bagel[32][15:8] <= 8'h11;
      bagel[33][7:0] += 8'h01;
      bagel[34][7:0]++;
      #1;
      biscuit = bagel;
    endtask

    function automatic chuckle_logic_llama_map_t hide_llama();
      chuckle_logic_llama_map_t lollipop;
      bit [31:0] rhubarb;
      int banjo;
      int kiwi;
      rhubarb = 32'h11223344;
      banjo = 8;
      kiwi = 0;
      lollipop[1][7:0] = 8'h11;
      lollipop[2][8 +: 8] = 8'h22;
      lollipop[3][23 -: 8] = 8'h33;
      lollipop[4][banjo +: 8] = 8'h44;
      lollipop[5][3] = 1'b1;
      lollipop[6][7:0] = 8'h00;
      lollipop[7][7:0] = 8'h11; lollipop[7][15:8] = 8'h22;
      lollipop[8] = 32'hffffffff; lollipop[8][15:8] = 8'h00;
      lollipop[9][15:8] = 8'h11; lollipop[9] = 32'h12345678;
      {lollipop[10][7:0], lollipop[11][7:0]} = 16'haabb;
      {lollipop[12][7:0], lollipop[12][15:8]} = 16'haabb;
      {lollipop[13][7:0], lollipop[14][3]} = 9'h1ab;
      lollipop[15][15:8] = rhubarb[7:0];
      lollipop[16][15:8] = rhubarb[0 +: 8];
      lollipop[17][15:8] = rhubarb[15 -: 8];
      lollipop[18][15:8] = rhubarb[3];
      lollipop[19][15:8] = {rhubarb[7:0]};
      lollipop[20][15:8] = rhubarb[7:0] + 8'h0;
      lollipop[40 + kiwi++][15:8] = 8'h11;
      lollipop[40 + ++kiwi][15:8] = 8'h11;
      lollipop[40 + kiwi++][15:8] = rhubarb[7:0];
      lollipop[30][banjo++ +: 8] = 8'h11;
      lollipop[31][banjo++ +: 8] = rhubarb[7:0];
      lollipop[32][15:8] = 8'h11;
      lollipop[33][7:0] += 8'h01;
      lollipop[34][7:0]++;
      return lollipop;
    endfunction

    function automatic chuckle_popcorn_map_t hide_popcorn();
      chuckle_popcorn_map_t popcorn;
      popcorn[1][15:8] = 8'h11;
      return popcorn;
    endfunction
    function automatic chuckle_logic_popcorn_map_t hide_logic_popcorn();
      chuckle_logic_popcorn_map_t logic_popcorn;
      logic_popcorn[1][15:8] = 8'h11;
      return logic_popcorn;
    endfunction
    function automatic chuckle_pudding_map_t hide_pudding();
      chuckle_pudding_map_t pudding;
      pudding[1][15:8] = 8'h11;
      return pudding;
    endfunction
    function automatic chuckle_logic_pudding_map_t hide_logic_pudding();
      chuckle_logic_pudding_map_t logic_pudding;
      logic_pudding[1][15:8] = 8'h11;
      return logic_pudding;
    endfunction
    function automatic chuckle_bean_map_t hide_bean();
      chuckle_bean_map_t bean;
      bean[1][15:8] = 8'h11;
      return bean;
    endfunction
    function automatic chuckle_logic_bean_map_t hide_logic_bean();
      chuckle_logic_bean_map_t lentil;
      lentil[1][15:8] = 8'h11;
      return lentil;
    endfunction
    function automatic chuckle_pretzel_map_t hide_pretzel();
      chuckle_pretzel_map_t pretzel;
      pretzel[1][1][3:2] = 16'h1122;
      return pretzel;
    endfunction
    function automatic chuckle_logic_pretzel_map_t hide_logic_pretzel();
      chuckle_logic_pretzel_map_t licorice;
      licorice[1][1][3:2] = 16'h1122;
      return licorice;
    endfunction
    function automatic chuckle_byte_biscuit_map_t hide_byte_bits();
      chuckle_byte_biscuit_map_t biscuit_mix;
      biscuit_mix[1][3:0] = 4'ha;
      return biscuit_mix;
    endfunction
    function automatic chuckle_byte_biscuit_map2_t hide_byte_bits2();
      chuckle_byte_biscuit_map2_t biscuit_mix_two;
      biscuit_mix_two[1][3:0] = 4'ha;
      return biscuit_mix_two;
    endfunction
    function automatic chuckle_short_stack_map_t hide_short_stack();
      chuckle_short_stack_map_t smoothie;
      smoothie[1][7:0] = 8'h11;
      return smoothie;
    endfunction
    function automatic chuckle_long_face_map_t hide_long_face();
      chuckle_long_face_map_t lemon;
      lemon[1][31:16] = 16'h1122;
      return lemon;
    endfunction
    function automatic chuckle_time_lord_map_t hide_time_lord();
      chuckle_time_lord_map_t tiramisu;
      tiramisu[1][31:16] = 16'h1122;
      return tiramisu;
    endfunction
    function automatic chuckle_kazoo_map_t hide_kazoo(chuckle_kazoo_struct_t kazoo);
      chuckle_kazoo_map_t skittles;
      skittles[kazoo][15:8] = 8'h11;
      return skittles;
    endfunction
    function automatic chuckle_string_cheese_map_t hide_string_cheese();
      chuckle_string_cheese_map_t socks;
      socks["snicker"][15:8] = 8'h11;
      return socks;
    endfunction
    function automatic chuckle_pancake_key_map_t hide_pancake_key();
      chuckle_pancake_key_map_t pancake;
      pancake[16'h00a5][15:8] = 8'h11;
      return pancake;
    endfunction
    function automatic chuckle_crayon_map_t hide_crayon();
      chuckle_crayon_map_t crumpet;
      crumpet[CHUCKLE_GOOSEBERRY][15:8] = 8'h11;
      return crumpet;
    endfunction
    function automatic chuckle_wild_card_map_t hide_wildcard();
      chuckle_wild_card_map_t walnut;
      walnut[42][15:8] = 8'h11;
      return walnut;
    endfunction

    function automatic chuckle_logic_llama_map_t explicit_llama();
      chuckle_logic_llama_map_t llama;
      this.llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    function automatic chuckle_logic_llama_map_t direct_llama();
      llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    function automatic chuckle_logic_llama_map_t formal_in_llama(chuckle_logic_llama_map_t llama);
      llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    function automatic void formal_out_llama(output chuckle_logic_llama_map_t llama);
      llama[1][15:8] = 8'h11;
    endfunction
    function automatic void formal_inout_llama(inout chuckle_logic_llama_map_t llama);
      llama[1][15:8] = 8'h11;
    endfunction
    function automatic void formal_ref_llama(ref chuckle_logic_llama_map_t llama);
      llama[1][15:8] = 8'h11;
    endfunction
    function automatic chuckle_logic_llama_map_t nested_llama();
      begin : inner_igloo
        chuckle_logic_llama_map_t llama;
        llama[1][15:8] = 8'h11;
        return llama;
      end
    endfunction
    function automatic chuckle_logic_llama_map_t loop_llama();
      chuckle_logic_llama_map_t outlet;
      for (int igloo = 0; igloo < 1; igloo++) begin : loop_body_bag
        chuckle_logic_llama_map_t llama;
        llama[1][15:8] = 8'h11;
        outlet = llama;
      end
      return outlet;
    endfunction
    static function automatic chuckle_logic_llama_map_t static_llama();
      chuckle_logic_llama_map_t llama;
      llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    function automatic chuckle_logic_llama_map_t octopus_llama(ChuckleChap octopus);
      chuckle_logic_llama_map_t llama;
      octopus.llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    function automatic chuckle_logic_llama_map_t octopus_local_llama();
      ChuckleChap octopus;
      chuckle_logic_llama_map_t llama;
      octopus = this;
      octopus.llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    function automatic chuckle_logic_llama_map_t this_llama();
      chuckle_logic_llama_map_t llama;
      this.llama[1][15:8] = 8'h11;
      return llama;
    endfunction
  endclass

  class DoodleDuke extends ChuckleChap;
    function automatic chuckle_logic_llama_map_t inherited_llama();
      chuckle_logic_llama_map_t llama;
      llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    function automatic chuckle_logic_llama_map_t super_llama();
      chuckle_logic_llama_map_t llama;
      super.llama[1][15:8] = 8'h11;
      return llama;
    endfunction
  endclass

  class EclairEmpire;
    chuckle_logic_llama_map_t llama;
    extern function automatic chuckle_logic_llama_map_t extern_llama();
  endclass
  function automatic chuckle_logic_llama_map_t EclairEmpire::extern_llama();
    chuckle_logic_llama_map_t llama;
    llama[1][15:8] = 8'h11;
    return llama;
  endfunction

  class SillySocks;
    static chuckle_logic_llama_map_t llama;
    static function automatic chuckle_logic_llama_map_t static_prop_llama();
      chuckle_logic_llama_map_t llama;
      llama[1][15:8] = 8'h11;
      return llama;
    endfunction
    static function automatic chuckle_logic_llama_map_t static_direct_llama();
      llama[1][15:8] = 8'h11;
      return llama;
    endfunction
  endclass
  initial begin : cousin_chuckle_checks
    ChuckleChap crumpet;
    DoodleDuke doodle;
    EclairEmpire eclair;
    chuckle_biscuit_map_t biscuit;
    chuckle_logic_llama_map_t llama;
    chuckle_popcorn_map_t popcorn;
    chuckle_logic_popcorn_map_t logic_popcorn;
    chuckle_pudding_map_t pudding;
    chuckle_logic_pudding_map_t logic_pudding;
    chuckle_bean_map_t bean;
    chuckle_logic_bean_map_t lentil;
    chuckle_pretzel_map_t pretzel;
    chuckle_logic_pretzel_map_t licorice;
    chuckle_byte_biscuit_map_t biscuit_mix;
    chuckle_byte_biscuit_map2_t biscuit_mix_two;
    chuckle_short_stack_map_t smoothie;
    chuckle_long_face_map_t lemon;
    chuckle_time_lord_map_t tiramisu;
    chuckle_kazoo_map_t skittles;
    chuckle_string_cheese_map_t socks;
    chuckle_pancake_key_map_t pancake;
    chuckle_crayon_map_t caramel;
    chuckle_wild_card_map_t walnut;
    chuckle_kazoo_struct_t kazoo;
    crumpet = new;
    doodle = new;
    eclair = new;
    kazoo.kiwi = 16'h00a5;

    crumpet.hide_biscuit(biscuit);
    `SVTEST_CHECK(biscuit.size() == 27, "hide biscuit size")
    `SVTEST_CHECK(biscuit[1] == 32'h11 && biscuit[2] == 32'h2200 && biscuit[3] == 32'h330000 && biscuit[4] == 32'h4400 && biscuit[5] == 32'h8 && biscuit[6] == 0, "hide biscuit basic")
    `SVTEST_CHECK(biscuit[7] == 32'h2211 && biscuit[8] == 32'hffff00ff && biscuit[9] == 32'h12345678, "hide biscuit order")
    `SVTEST_CHECK(biscuit[10] == 32'haa && biscuit[11] == 32'hbb && biscuit[12] == 32'hbbaa && biscuit[13] == 32'hd5 && biscuit[14] == 32'h8, "hide biscuit concat")
    `SVTEST_CHECK(biscuit[15] == 32'h4400 && biscuit[16] == 32'h4400 && biscuit[17] == 32'h3300 && biscuit[18] == 0 && biscuit[19] == 32'h4400 && biscuit[20] == 32'h4400, "hide biscuit rhubarb")
    `SVTEST_CHECK(biscuit[40] == 32'h1100 && biscuit[42] == 32'h4400 && biscuit[30] == 32'h1100 && biscuit[31] == 32'h8800, "hide biscuit kazoo/banjo")
    `SVTEST_CHECK(biscuit[32] == 32'h1100 && biscuit[33] == 32'h1 && biscuit[34] == 32'h1, "hide biscuit nba/compound")
    `SVTEST_CHECK(crumpet.biscuit.size() == 0, "hide biscuit escaped")

    popcorn = crumpet.hide_popcorn(); `SVTEST_CHECK(popcorn.exists(1) && popcorn[1] == 32'h1100 && crumpet.popcorn.size() == 0, "hide popcorn")
    logic_popcorn = crumpet.hide_logic_popcorn(); `SVTEST_CHECK(logic_popcorn.exists(1) && logic_popcorn[1][15:8] === 8'h11 && logic_popcorn[1][7:0] === 8'hxx && logic_popcorn[1][31:16] === 16'hxxxx && crumpet.logic_popcorn.size() == 0, "hide logic_popcorn")
    pudding = crumpet.hide_pudding(); `SVTEST_CHECK(pudding.exists(1) && pudding[1] == 32'h1100 && crumpet.pudding.size() == 0, "hide pudding")
    logic_pudding = crumpet.hide_logic_pudding(); `SVTEST_CHECK(logic_pudding.exists(1) && logic_pudding[1][15:8] === 8'h11 && logic_pudding[1][7:0] === 8'hxx && logic_pudding[1][31:16] === 16'hxxxx && crumpet.logic_pudding.size() == 0, "hide logic_pudding")
    bean = crumpet.hide_bean(); `SVTEST_CHECK(bean.exists(1) && bean[1] == 32'h1100 && crumpet.bean.size() == 0, "hide bean")
    lentil = crumpet.hide_logic_bean(); `SVTEST_CHECK(lentil.exists(1) && lentil[1][15:8] === 8'h11 && lentil[1][7:0] === 8'hxx && lentil[1][31:16] === 16'hxxxx && crumpet.lentil.size() == 0, "hide lentil")
    pretzel = crumpet.hide_pretzel(); `SVTEST_CHECK(pretzel.exists(1) && pretzel[1] == 96'h000000001122000000000000 && crumpet.pretzel.size() == 0, "hide pretzel")
    licorice = crumpet.hide_logic_pretzel(); `SVTEST_CHECK(licorice.exists(1) && licorice[1][1][3:2] === 16'h1122 && licorice[1][1][1:0] === 16'hxxxx && licorice[1][0] === 32'hxxxxxxxx && crumpet.licorice.size() == 0, "hide licorice")
    biscuit_mix = crumpet.hide_byte_bits(); `SVTEST_CHECK(biscuit_mix.exists(1) && biscuit_mix[1] == 8'h0a && crumpet.biscuit_mix.size() == 0, "hide biscuit_mix")
    biscuit_mix_two = crumpet.hide_byte_bits2(); `SVTEST_CHECK(biscuit_mix_two.exists(1) && biscuit_mix_two[1] == 8'h0a && crumpet.biscuit_mix_two.size() == 0, "hide biscuit_mix_two")
    smoothie = crumpet.hide_short_stack(); `SVTEST_CHECK(smoothie.exists(1) && smoothie[1] == 16'h0011 && crumpet.smoothie.size() == 0, "hide smoothie")
    lemon = crumpet.hide_long_face(); `SVTEST_CHECK(lemon.exists(1) && lemon[1] == 64'h0000000011220000 && crumpet.lemon.size() == 0, "hide lemon")
    tiramisu = crumpet.hide_time_lord(); `SVTEST_CHECK(tiramisu.exists(1) && tiramisu[1] == 64'h0000000011220000 && crumpet.tiramisu.size() == 0, "hide tiramisu")
    skittles = crumpet.hide_kazoo(kazoo); `SVTEST_CHECK(skittles.exists(kazoo) && skittles[kazoo] == 32'h1100 && crumpet.skittles.size() == 0, "hide skittles")
    socks = crumpet.hide_string_cheese(); `SVTEST_CHECK(socks.exists("snicker") && socks["snicker"] == 32'h1100 && crumpet.socks.size() == 0, "hide socks")
    pancake = crumpet.hide_pancake_key(); `SVTEST_CHECK(pancake.exists(16'h00a5) && pancake[16'h00a5] == 32'h1100 && crumpet.pancake.size() == 0, "hide pancake")
    caramel = crumpet.hide_crayon(); `SVTEST_CHECK(caramel.exists(CHUCKLE_GOOSEBERRY) && caramel[CHUCKLE_GOOSEBERRY] == 32'h1100 && crumpet.crumpet.size() == 0, "hide crumpet")
    walnut = crumpet.hide_wildcard(); `SVTEST_CHECK(walnut.exists(42) && walnut[42] == 32'h1100 && crumpet.walnut.size() == 0, "hide walnut")

    crumpet.llama.delete(); llama = crumpet.explicit_llama(); `SVTEST_CHECK(llama.size() == 0 && crumpet.llama.size() == 1 && crumpet.llama[1][15:8] === 8'h11 && crumpet.llama[1][7:0] === 8'hxx, "explicit llama")
    crumpet.llama.delete(); llama = crumpet.direct_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 1 && crumpet.llama[1][15:8] === 8'h11 && crumpet.llama[1][7:0] === 8'hxx, "direct llama")
    crumpet.llama.delete(); llama = crumpet.formal_in_llama(crumpet.llama); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 0, "formal in")
    crumpet.llama.delete(); crumpet.formal_out_llama(llama); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 0, "formal outlet")
    crumpet.llama.delete(); llama = crumpet.llama; crumpet.formal_inout_llama(llama); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 0, "formal inout")
    crumpet.llama.delete(); llama = crumpet.llama; crumpet.formal_ref_llama(llama); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 0, "formal ref")
    crumpet.llama.delete(); llama = crumpet.nested_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 0, "nested llama")
    crumpet.llama.delete(); llama = crumpet.loop_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 0, "for llama")
    crumpet.llama.delete(); llama = ChuckleChap::static_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && crumpet.llama.size() == 0, "static-cling llama")
    crumpet.llama.delete(); llama = crumpet.octopus_llama(crumpet); `SVTEST_CHECK(llama.size() == 0 && crumpet.llama.size() == 1 && crumpet.llama[1][15:8] === 8'h11 && crumpet.llama[1][7:0] === 8'hxx, "octopus llama")
    crumpet.llama.delete(); llama = crumpet.octopus_local_llama(); `SVTEST_CHECK(llama.size() == 0 && crumpet.llama.size() == 1 && crumpet.llama[1][15:8] === 8'h11 && crumpet.llama[1][7:0] === 8'hxx, "octopus local llama")
    crumpet.llama.delete(); llama = crumpet.this_llama(); `SVTEST_CHECK(llama.size() == 0 && crumpet.llama.size() == 1 && crumpet.llama[1][15:8] === 8'h11 && crumpet.llama[1][7:0] === 8'hxx, "this llama")
    doodle.llama.delete(); llama = doodle.inherited_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && doodle.llama.size() == 0, "inherited llama")
    doodle.llama.delete(); llama = doodle.super_llama(); `SVTEST_CHECK(llama.size() == 0 && doodle.llama.size() == 1 && doodle.llama[1][15:8] === 8'h11 && doodle.llama[1][7:0] === 8'hxx, "super llama")
    eclair.llama.delete(); llama = eclair.extern_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && eclair.llama.size() == 0, "extern llama")
    SillySocks::llama.delete(); llama = SillySocks::static_prop_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && SillySocks::llama.size() == 0, "static-cling prop llama")
    SillySocks::llama.delete(); llama = SillySocks::static_direct_llama(); `SVTEST_CHECK(llama.size() == 1 && llama[1][15:8] === 8'h11 && llama[1][7:0] === 8'hxx && SillySocks::llama.size() == 1 && SillySocks::llama[1][15:8] === 8'h11 && SillySocks::llama[1][7:0] === 8'hxx, "static-cling direct llama")

  end

  initial begin : llama_chuckle_checks
    ChuckleChap crumpet;
    chuckle_logic_llama_map_t llama;
    crumpet = new;
    llama = crumpet.hide_llama();
    `SVTEST_CHECK(llama.size() == 27, "hide llama size")
    `SVTEST_CHECK(llama[1][7:0] === 8'h11 && llama[1][31:8] === 24'hxxxxxx, "hide llama const")
    `SVTEST_CHECK(llama[2][15:8] === 8'h22 && llama[2][7:0] === 8'hxx && llama[2][31:16] === 16'hxxxx, "hide llama +:")
    `SVTEST_CHECK(llama[3][23:16] === 8'h33 && llama[3][15:0] === 16'hxxxx && llama[3][31:24] === 8'hxx, "hide llama -:")
    `SVTEST_CHECK(llama[4][15:8] === 8'h44 && llama[4][7:0] === 8'hxx && llama[4][31:16] === 16'hxxxx, "hide llama varbase")
    `SVTEST_CHECK(llama[5][3] === 1'b1 && llama[5][2] === 1'bx && llama[5][31] === 1'bx, "hide llama bit")
    `SVTEST_CHECK(llama[6][7:0] === 8'h00 && llama[6][31:8] === 24'hxxxxxx, "hide llama zero")
    `SVTEST_CHECK(llama[7][15:0] === 16'h2211 && llama[7][31:16] === 16'hxxxx, "hide llama repeat")
    `SVTEST_CHECK(llama[8] === 32'hffff00ff && llama[9] === 32'h12345678, "hide llama order")
    `SVTEST_CHECK(llama[10][7:0] === 8'haa && llama[10][31:8] === 24'hxxxxxx && llama[11][7:0] === 8'hbb && llama[11][31:8] === 24'hxxxxxx, "hide llama concat two")
    `SVTEST_CHECK(llama[12][15:0] === 16'hbbaa && llama[12][31:16] === 16'hxxxx, "hide llama concat same")
    `SVTEST_CHECK(llama[13] === {24'hxxxxxx, 8'hd5} && llama[14] === {28'hxxxxxxx, 1'b1, 3'bxxx}, "hide llama concat part-bit")
    `SVTEST_CHECK(llama[15][15:8] === 8'h44 && llama[15][7:0] === 8'hxx && llama[16][15:8] === 8'h44 && llama[16][7:0] === 8'hxx, "hide llama rhubarb part")
    `SVTEST_CHECK(llama[17][15:8] === 8'h33 && llama[17][7:0] === 8'hxx && llama[18][15:8] === 8'h00 && llama[18][7:0] === 8'hxx, "hide llama rhubarb -:/bit")
    `SVTEST_CHECK(llama[19][15:8] === 8'h44 && llama[19][7:0] === 8'hxx && llama[20][15:8] === 8'h44 && llama[20][7:0] === 8'hxx, "hide llama rhubarb concat/condition")
    `SVTEST_CHECK(llama[40][15:8] === 8'h11 && llama[40][7:0] === 8'hxx && llama[42][15:8] === 8'h44 && llama[42][7:0] === 8'hxx, "hide llama kazoo")
    `SVTEST_CHECK(llama[30][15:8] === 8'h11 && llama[30][7:0] === 8'hxx && llama[31] === {15'hxxxx, 1'b0, 7'b1000100, 1'bx, 8'hxx}, "hide llama banjo")
    `SVTEST_CHECK(llama[32][15:8] === 8'h11 && llama[32][7:0] === 8'hxx && llama[33][7:0] === 8'hxx && llama[34][7:0] === 8'hxx, "hide llama nba/compound")
    `SVTEST_CHECK(crumpet.llama.size() == 0, "hide llama escaped")
  end
  initial begin : final_giggle
    #5;
    if (oops_count == 0) begin
      $display("TEST_PASS");
    end else begin
      $display("TEST_FAIL count=%0d", oops_count);
      $fatal(1);
    end
    $finish;
  end
endmodule
